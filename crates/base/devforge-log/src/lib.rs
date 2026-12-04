//! Logging for DevForge processes.
//!
//! Library crates only emit `tracing` events. Executables call [`init`] once. Work done on
//! behalf of a plugin runs inside [`plugin_span`], so every line can be attributed to (and
//! filtered by) the plugin that caused it, e.g. `DEVFORGE_LOG=info,plugin{id=...}=debug`.

use std::path::PathBuf;

use devforge_base::{Error, PluginId, Result};
use tracing::Span;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Environment variable holding a filter directive that overrides [`LogConfig::filter`].
pub const FILTER_ENV: &str = "DEVFORGE_LOG";

/// Where and how much to log.
#[derive(Debug, Clone)]
pub struct LogConfig {
    /// Default filter directive, e.g. `info` or `warn,devforge_vfs=debug`.
    pub filter: String,
    /// Write human-readable lines to stderr.
    pub stderr: bool,
    /// Directory for daily rolling log files; `None` disables file logging.
    pub directory: Option<PathBuf>,
    /// File name prefix inside `directory`, e.g. `devforge` gives `devforge.2026-12-03`.
    pub file_prefix: String,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            filter: "info".into(),
            stderr: true,
            directory: None,
            file_prefix: "devforge".into(),
        }
    }
}

/// Keeps the background file writer alive; drop it last so buffered lines are flushed.
#[derive(Debug)]
#[must_use = "dropping the guard stops file logging"]
pub struct LogGuard {
    _file: Option<WorkerGuard>,
}

/// Resolves the filter: `DEVFORGE_LOG` wins over the configured default.
pub fn resolve_filter(configured: &str, from_env: Option<&str>) -> Result<EnvFilter> {
    let directive = from_env
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(configured);
    EnvFilter::try_new(directive)
        .map_err(|_| Error::new("log.filter.invalid").with("filter", directive))
}

/// Installs the global subscriber. Fails if one is already installed.
pub fn init(config: &LogConfig) -> Result<LogGuard> {
    let env = std::env::var(FILTER_ENV).ok();
    let filter = resolve_filter(&config.filter, env.as_deref())?;

    let stderr_layer = config
        .stderr
        .then(|| fmt::layer().with_writer(std::io::stderr).with_target(true));

    let (file_layer, file_guard) = match &config.directory {
        Some(directory) => {
            std::fs::create_dir_all(directory).map_err(|err| {
                Error::new("log.directory.create-failed")
                    .with("path", directory.display().to_string())
                    .with("reason", err.to_string())
            })?;
            let appender = tracing_appender::rolling::daily(directory, &config.file_prefix);
            let (writer, guard) = tracing_appender::non_blocking(appender);
            let layer = fmt::layer().with_writer(writer).with_ansi(false);
            (Some(layer), Some(guard))
        }
        None => (None, None),
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init()
        .map_err(|_| Error::new("log.already-initialized"))?;

    Ok(LogGuard { _file: file_guard })
}

/// A span attributing the work inside it to `plugin`.
pub fn plugin_span(plugin: &PluginId) -> Span {
    tracing::info_span!("plugin", id = %plugin)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
