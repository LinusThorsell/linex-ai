use std::{fmt, sync::Arc};

use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use linex_application::{Clock, SystemClock};
use linex_manager::{
    config::{ConfigError, ManagerConfig},
    http::{health::UnavailableDatabaseProbe, request_context::ProxyPolicy, router},
    openapi, shutdown, telemetry,
};

#[derive(Debug)]
enum StartupError {
    Configuration(ConfigError),
    Telemetry(telemetry::TelemetryError),
    Bind,
    Serve,
    OpenApi,
    InvalidCommand,
}

impl fmt::Display for StartupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(error) => fmt::Display::fmt(error, formatter),
            Self::Telemetry(error) => fmt::Display::fmt(error, formatter),
            Self::Bind => formatter.write_str("HTTP listener could not bind"),
            Self::Serve => formatter.write_str("HTTP server stopped unexpectedly"),
            Self::OpenApi => formatter.write_str("OpenAPI generation failed"),
            Self::InvalidCommand => formatter.write_str("expected command: serve or openapi"),
        }
    }
}

impl From<ConfigError> for StartupError {
    fn from(value: ConfigError) -> Self {
        Self::Configuration(value)
    }
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("linex-manager startup failed: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), StartupError> {
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    let command = arguments.next().unwrap_or_else(|| "serve".into());
    if arguments.next().is_some() {
        return Err(StartupError::InvalidCommand);
    }
    match command.to_str() {
        Some("openapi") => {
            let document = openapi::canonical_json().map_err(|_| StartupError::OpenApi)?;
            print!("{document}");
            Ok(())
        }
        Some("serve") => serve().await,
        _ => Err(StartupError::InvalidCommand),
    }
}

async fn serve() -> Result<(), StartupError> {
    let loaded = ManagerConfig::from_process_environment()?;
    telemetry::init(&loaded.config.runtime.log_filter).map_err(StartupError::Telemetry)?;
    for warning in &loaded.warnings {
        tracing::warn!(target: "linex_manager", setting = warning.setting(), "unknown_configuration_setting");
    }
    let started_at = SystemClock.now();
    tracing::info!(target: "linex_manager", started_at = %started_at, "manager_starting");

    let proxy_policy = ProxyPolicy::new(loaded.config.runtime.trusted_proxy_cidrs.clone());
    let app = router(Arc::new(UnavailableDatabaseProbe), proxy_policy);
    let listener = tokio::net::TcpListener::bind(loaded.config.runtime.bind_addr)
        .await
        .map_err(|_| StartupError::Bind)?;
    let service: IntoMakeServiceWithConnectInfo<_, std::net::SocketAddr> =
        app.into_make_service_with_connect_info();
    axum::serve(listener, service)
        .with_graceful_shutdown(shutdown::signal())
        .await
        .map_err(|_| StartupError::Serve)
}
