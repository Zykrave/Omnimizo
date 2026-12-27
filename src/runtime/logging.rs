//! Local diagnostic logging and fatal-error presentation.

use std::fs;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

use crate::error::OmnimizoError;
use crate::platform;
use crate::runtime::paths::AppPaths;

/// Keeps the non-blocking log writer alive. Dropping it flushes pending log lines.
pub struct LogGuard {
    _worker: WorkerGuard,
}

/// Initialize rolling daily file logging under the user's local Omnimizo directory.
///
/// The caller must keep the returned guard alive for as long as logging is needed.
pub fn init(paths: &AppPaths) -> Result<LogGuard, OmnimizoError> {
    fs::create_dir_all(paths.log_dir())
        .map_err(|error| OmnimizoError::io(paths.log_dir(), error))?;

    let appender = tracing_appender::rolling::daily(paths.log_dir(), "omnimizo.log");
    let (writer, worker) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true);

    tracing_subscriber::registry()
        .with(filter)
        .with(layer)
        .try_init()
        .map_err(|error| OmnimizoError::Logging(error.to_string()))?;

    Ok(LogGuard { _worker: worker })
}

/// Route panics through tracing so release builds without a console still leave evidence.
pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "unhandled panic in Omnimizo");
        default_hook(info);
    }));
}

/// Show a fatal startup error without requiring a console window.
pub fn show_fatal_error(message: &str) {
    platform::show_error("Omnimizo", message);
}
