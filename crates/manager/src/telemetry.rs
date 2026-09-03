//! Structured, safe-by-construction Manager tracing.

use std::fmt;

use tracing_subscriber::{
    EnvFilter,
    fmt::{MakeWriter, SubscriberBuilder},
};

/// Safe tracing initialization failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TelemetryError {
    InvalidFilter,
    AlreadyInitialized,
}

impl fmt::Display for TelemetryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidFilter => "invalid tracing filter",
            Self::AlreadyInitialized => "tracing is already initialized",
        })
    }
}

impl std::error::Error for TelemetryError {}

/// Initialize newline-delimited JSON tracing to stdout.
///
/// # Errors
///
/// Returns an error when the filter is invalid or a global subscriber exists.
pub fn init(filter: &str) -> Result<(), TelemetryError> {
    tracing::subscriber::set_global_default(subscriber(filter, std::io::stdout)?)
        .map_err(|_| TelemetryError::AlreadyInitialized)
}

/// Build the production JSON subscriber with an injectable writer for tests.
///
/// # Errors
///
/// Returns [`TelemetryError::InvalidFilter`] when the filter cannot be parsed.
pub fn subscriber<W>(
    filter: &str,
    writer: W,
) -> Result<impl tracing::Subscriber + Send + Sync, TelemetryError>
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let filter = EnvFilter::builder()
        .with_regex(false)
        .parse(filter)
        .map_err(|_| TelemetryError::InvalidFilter)?;
    Ok(SubscriberBuilder::default()
        .json()
        .with_current_span(false)
        .with_span_list(false)
        .with_target(true)
        .with_writer(writer)
        .with_env_filter(filter)
        .finish())
}
