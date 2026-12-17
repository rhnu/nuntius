//! The parser and font rasterizer run in a separate, time-limited process.
mod diagnostics;
mod worker;

use std::{io::Write, process::Stdio, sync::Arc, time::Duration};

use anyhow::Context;
use nuntius_core::{
    BotError,
    diagnostics::{LatexDiagnostic, MAX_DIAGNOSTIC_BYTES},
};
use tempfile::NamedTempFile;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::Semaphore,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use tracing::Instrument;
pub use worker::run_worker;

use crate::{ByteBudget, MAX_PNG_BYTES, Media, MediaPool};

pub const WORKER_ARGUMENT: &str = "--render-latex";
pub const FONT_LICENSE: &str = include_str!("../../../assets/fonts/OFL.txt");
pub const MAX_SOURCE_UNITS: usize = 2_000;
const FONT: &[u8] = include_bytes!("../../../assets/fonts/NotoSerifSC.ttf");
const TIMEOUT: Duration = Duration::from_secs(10);

/// Validate the original text without shifting parser positions.
///
/// # Errors
/// Rejects blank or oversized Discord input.
pub fn validate_source(source: &str) -> Result<(), BotError> {
    if source.trim().is_empty() {
        return Err(BotError::LatexDiagnostic(LatexDiagnostic::empty()));
    }
    if source.encode_utf16().count() > MAX_SOURCE_UNITS {
        return Err(BotError::LatexSize);
    }
    Ok(())
}

pub struct LatexService {
    pool: MediaPool,
    slots: Arc<Semaphore>,
    font: Arc<NamedTempFile>,
}

impl LatexService {
    /// # Errors
    /// Reports a failure to stage the embedded Unicode font.
    pub fn new(pool: MediaPool, concurrency: usize) -> anyhow::Result<Self> {
        let mut font = tempfile::Builder::new()
            .prefix("nuntius-")
            .suffix(".ttf")
            .tempfile()
            .context("creating temporary formula font")?;
        font.write_all(FONT)
            .context("writing embedded formula font")?;
        font.flush().context("flushing formula font")?;
        Ok(Self {
            pool,
            slots: Arc::new(Semaphore::new(concurrency)),
            font: Arc::new(font),
        })
    }

    /// # Errors
    /// Reports invalid input, busy or failed rendering, and oversized output.
    #[tracing::instrument(skip_all)]
    pub async fn render(&self, source: String, upload_limit: u64) -> Result<Media, BotError> {
        validate_source(&source)?;
        let slot = Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_busy| BotError::LatexBusy)?;
        let stop = self.pool.stop.child_token();
        let _guard = stop.clone().drop_guard();
        let font = Arc::clone(&self.font);
        let budget = self.pool.budget.clone();
        // The tracked owner retains the slot and font until the process has been reaped,
        // even when a cancelled interaction drops the future awaiting its result.
        self.pool
            .tasks
            .spawn(
                async move {
                    let _slot = slot;
                    render_once(&font, &source, upload_limit, &budget, stop).await
                }
                .in_current_span(),
            )
            .await
            .map_err(|cause| {
                BotError::LatexRender
                    .context("joining formula renderer", std::io::Error::from(cause))
            })?
    }
}

async fn render_once(
    font: &NamedTempFile,
    source: &str,
    upload_limit: u64,
    budget: &ByteBudget,
    stop: CancellationToken,
) -> Result<Media, BotError> {
    if stop.is_cancelled() {
        return Err(BotError::Busy);
    }
    let executable = std::env::current_exe()
        .map_err(|cause| BotError::LatexRender.context("locating formula worker", cause))?;
    let mut command = Command::new(executable);
    command
        .arg(WORKER_ARGUMENT)
        .env_clear()
        .env("RATEX_UNICODE_FONT", font.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Parser panics and font diagnostics can contain the original source.
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command
        .spawn()
        .map_err(|cause| BotError::LatexRender.context("starting formula worker", cause))?;
    let result = tokio::select! {
        biased;
        () = stop.cancelled() => Err(BotError::Busy),
        result = timeout(TIMEOUT, exchange(&mut child, source, upload_limit, budget)) => {
            result.unwrap_or_else(|cause| Err(BotError::LatexRender.context("formula worker deadline", cause)))
        }
    };
    // Child::kill awaits process exit. A failed kill still needs an explicit wait.
    if child.id().is_some()
        && let Err(cause) = child.kill().await
    {
        tracing::warn!(
            ?cause,
            "could not terminate formula worker, waiting for exit"
        );
        if let Err(cause) = child.wait().await {
            tracing::warn!(?cause, "could not reap formula worker");
        }
    }
    result
}

async fn exchange(
    child: &mut Child,
    source: &str,
    upload_limit: u64,
    budget: &ByteBudget,
) -> Result<Media, BotError> {
    let mut input = child.stdin.take().ok_or(BotError::LatexRender)?;
    input
        .write_all(source.as_bytes())
        .await
        .map_err(|cause| BotError::LatexRender.context("writing formula worker input", cause))?;
    input
        .shutdown()
        .await
        .map_err(|cause| BotError::LatexRender.context("closing formula worker input", cause))?;
    drop(input);
    let mut output = child.stdout.take().ok_or(BotError::LatexRender)?;
    // A private diagnostic must fit even if the attachment limit is unusually small.
    let limit = usize::try_from(upload_limit)
        .unwrap_or(usize::MAX)
        .clamp(MAX_DIAGNOSTIC_BYTES, MAX_PNG_BYTES);
    let mut body = budget.buffer(limit)?;
    let mut chunk = [0; 8192];
    loop {
        let len = output.read(&mut chunk).await.map_err(|cause| {
            BotError::LatexRender.context("reading formula worker output", cause)
        })?;
        if len == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..len])?;
    }
    let status = child
        .wait()
        .await
        .map_err(|cause| BotError::LatexRender.context("waiting for formula worker", cause))?;
    let bytes = body.as_ref();
    match status.code().and_then(|code| u8::try_from(code).ok()) {
        Some(0) => {
            if bytes.len() as u64 > upload_limit {
                return Err(BotError::ImageSize);
            }
            if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(BotError::LatexRender.context(
                    "reading formula worker output",
                    anyhow::anyhow!("missing PNG header"),
                ));
            }
            tracing::debug!(png_bytes = bytes.len(), "formula rendered");
            body.finish()
        },
        Some(worker::INVALID) => {
            let diagnostic = diagnostics::decode(bytes).ok_or_else(|| {
                BotError::InvalidLatex.context(
                    "reading formula diagnostic",
                    anyhow::anyhow!("invalid worker diagnostic"),
                )
            })?;
            Err(BotError::LatexDiagnostic(diagnostic))
        },
        Some(worker::TOO_LARGE) => Err(BotError::LatexSize),
        failure => {
            let action = match failure {
                Some(worker::IO_FAILURE) => "transferring formula worker data",
                Some(worker::RENDER_FAILURE) => "rasterizing formula",
                _ => "running formula worker",
            };
            Err(BotError::LatexRender.context(action, anyhow::anyhow!("{status}")))
        },
    }
}
