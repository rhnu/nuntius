use std::panic;

use anyhow::{Result, anyhow, bail};
use tracing::Metadata;
use tracing_error::{ErrorLayer, SpanTrace};
use tracing_subscriber::{EnvFilter, filter::filter_fn, fmt, prelude::*};

use crate::config::setting;

/// Never opt into SDK request traces. Discord webhook tokens are part of
/// the URL and gateway deserialization failures can contain complete events.
fn application(target: &str) -> bool {
    target == "nuntius" || target.starts_with("nuntius::") || target.starts_with("nuntius_")
}

pub(crate) fn init() -> Result<()> {
    let level = setting("RUST_LOG", "nuntius=info")?;
    let filter = EnvFilter::builder()
        .with_regex(false)
        .parse(level)
        .map_err(|_input| anyhow!("invalid RUST_LOG directive"))?;
    let registry = tracing_subscriber::registry()
        .with(filter_fn(|metadata: &Metadata<'_>| {
            application(metadata.target())
        }))
        .with(filter)
        .with(ErrorLayer::default());
    let output = fmt::layer().with_ansi(false).with_writer(std::io::stderr);
    match setting("LOG_FORMAT", "text")?.as_str() {
        "json" => registry.with(output.json()).try_init()?,
        "text" => registry.with(output).try_init()?,
        _ => bail!("LOG_FORMAT must be text or json"),
    }
    // Panic payloads may include user content. Keep the diagnostic location,
    // runtime backtrace and active span, without formatting the payload.
    panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map_or_else(|| "unknown".into(), ToString::to_string);
        let trace = SpanTrace::capture();
        let stack = std::backtrace::Backtrace::force_capture();
        tracing::error!(location, %trace, %stack, "unexpected panic (payload redacted)");
    }));
    Ok(())
}

#[cfg(test)]
mod tests;
