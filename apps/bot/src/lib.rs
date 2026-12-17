//! Process startup and shutdown. Media workers never load bot credentials.
mod config;
mod logging;

use std::{process::ExitCode, time::Duration};

use anyhow::{Context, Result, anyhow};
use nuntius_core::BotError;
use nuntius_storage::Store;
use tokio::time::{Instant, timeout_at};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::config::Config;

const SHUTDOWN_LIMIT: Duration = Duration::from_secs(25);

/// Start the bot after the binary has handled its configuration-free CLI modes.
///
/// # Errors
/// Returns startup errors that occurred before the logging subscriber was ready.
pub fn start() -> Result<ExitCode> {
    config::load_dotenv()?;
    logging::init()?;
    match start_runtime() {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            let report = error
                .downcast_ref::<BotError>()
                .map_or_else(|| format!("{error:?}"), BotError::report);
            tracing::error!(error = %report, "bot stopped");
            Ok(ExitCode::FAILURE)
        },
    }
}

fn start_runtime() -> Result<()> {
    let config = Config::read()?;
    let options = &config.options;
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        locale = options.locale.tag(),
        allowed_users = options.allowed.len(),
        disabled = ?options.disabled,
        media_slots = options.media_concurrency,
        media_bytes = options.media_bytes,
        preview_bytes = options.preview_bytes,
        latex_workers = options.latex_concurrency,
        tarot_workers = options.tarot_concurrency,
        "starting nuntius"
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(std::thread::available_parallelism()?.get().clamp(2, 4))
        .max_blocking_threads(8)
        .enable_all()
        .build()
        .context("create Tokio runtime")?;
    let mut remaining = Duration::ZERO;
    let result = runtime.block_on(supervise(config, &mut remaining));
    runtime.shutdown_timeout(remaining);
    result
}

async fn supervise(config: Config, remaining: &mut Duration) -> Result<()> {
    let stop = CancellationToken::new();
    let tasks = TaskTracker::new();
    let serving = async {
        let store = Store::open(&config.database, config.key).await?;
        let result = nuntius_discord::run(
            config.options,
            config.token,
            store.clone(),
            stop.clone(),
            tasks.clone(),
        )
        .await;
        stop.cancel();
        tasks.close();
        tasks.wait().await;
        store.close().await;
        result
    };
    tokio::pin!(serving);
    let signal = tokio::select! {
        result = &mut serving => return result,
        result = shutdown_signal() => result,
        () = stop.cancelled() => Ok(()),
    };
    let deadline = Instant::now() + SHUTDOWN_LIMIT;
    tracing::info!("draining bot and background work");
    stop.cancel();
    let result = timeout_at(deadline, serving).await.map_err(|_elapsed| {
        anyhow!("shutdown deadline exceeded, unconfirmed sends will not be replayed")
    })?;
    *remaining = deadline.saturating_duration_since(Instant::now());
    result?;
    signal?;
    tracing::info!("shutdown complete");
    Ok(())
}

#[cfg(unix)]
async fn shutdown_signal() -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _received = term.recv() => {},
    }
    Ok(())
}

#[cfg(not(unix))]
async fn shutdown_signal() -> Result<()> {
    tokio::signal::ctrl_c().await?;
    Ok(())
}
