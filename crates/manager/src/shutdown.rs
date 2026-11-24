//! Minimal graceful HTTP shutdown signal.

use std::{future::Future, io, time::Duration};
use tokio::sync::watch;

const HTTP_DRAIN_LIMIT: Duration = Duration::from_secs(10);

/// Allow in-flight requests to drain while bounding clients that stop reading.
///
/// # Errors
///
/// Returns a server error when the HTTP service fails.
pub async fn drain_http(
    server: impl Future<Output = io::Result<()>>,
    stopping: watch::Receiver<bool>,
) -> io::Result<()> {
    drain(server, stopping, HTTP_DRAIN_LIMIT).await
}

async fn drain(
    server: impl Future<Output = io::Result<()>>,
    mut stopping: watch::Receiver<bool>,
    limit: Duration,
) -> io::Result<()> {
    tokio::select! {
        biased;
        result = server => result,
        () = async {
            if stopping.wait_for(|value| *value).await.is_ok() {
                tokio::time::sleep(limit).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {
            tracing::warn!(target: "linex_manager", result = "http_drain_elapsed", "graceful_shutdown");
            Ok(())
        }
    }
}

/// Resolve on Ctrl-C or SIGTERM, whichever arrives first.
pub async fn signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            tracing::error!(target: "linex_manager", result = "signal_registration_failed", "shutdown_signal");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!(target: "linex_manager", result = "requested", "graceful_shutdown");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shutdown_bounds_an_http_peer_that_never_drains() {
        let (stop, stopping) = watch::channel(false);
        let server = std::future::pending::<io::Result<()>>();
        stop.send(true).unwrap();
        tokio::time::timeout(
            Duration::from_secs(1),
            drain(server, stopping, Duration::ZERO),
        )
        .await
        .unwrap()
        .unwrap();
    }
}
