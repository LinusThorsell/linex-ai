//! Truthful liveness and readiness operations.

use std::{future::Future, pin::Pin, sync::Arc};

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use serde::Serialize;
use utoipa::ToSchema;

/// Result of one operational readiness dependency check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeStatus {
    Healthy,
    Unavailable,
    Unhealthy,
}

/// Asynchronous readiness dependency boundary implemented by owning adapters.
pub trait ReadinessProbe: Send + Sync {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>>;
}

/// Fail-closed fallback used only when development/test omits a database URL.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableDatabaseProbe;

impl ReadinessProbe for UnavailableDatabaseProbe {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>> {
        Box::pin(async { ProbeStatus::Unavailable })
    }
}

/// Shared health dependencies.
#[derive(Clone)]
pub struct HealthState {
    database: Arc<dyn ReadinessProbe>,
}

impl HealthState {
    #[must_use]
    pub fn new(database: Arc<dyn ReadinessProbe>) -> Self {
        Self { database }
    }
}

impl std::fmt::Debug for HealthState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HealthState")
            .field("database", &"<readiness probe>")
            .finish()
    }
}

/// Exact public health response.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: HealthStatus,
}

/// Public health states; dependency detail stays private.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Alive,
    Ready,
    NotReady,
}

#[utoipa::path(
    get,
    path = "/health/live",
    operation_id = "getLiveness",
    tag = "health",
    responses(
        (status = 200, description = "The Manager process and event loop are alive", body = HealthResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))
        )
    )
)]
pub async fn liveness() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: HealthStatus::Alive,
    })
}

#[utoipa::path(
    get,
    path = "/health/ready",
    operation_id = "getReadiness",
    tag = "health",
    responses(
        (status = 200, description = "Configuration is valid and the database is accessible", body = HealthResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))
        ),
        (status = 503, description = "The Manager is not ready for traffic", body = HealthResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))
        )
    )
)]
pub async fn readiness(State(state): State<HealthState>) -> impl IntoResponse {
    match state.database.check().await {
        ProbeStatus::Healthy => (
            StatusCode::OK,
            Json(HealthResponse {
                status: HealthStatus::Ready,
            }),
        ),
        ProbeStatus::Unavailable => {
            tracing::warn!(target: "linex_manager", readiness_reason = "database_probe_unavailable", "readiness_check");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: HealthStatus::NotReady,
                }),
            )
        }
        ProbeStatus::Unhealthy => {
            tracing::warn!(target: "linex_manager", readiness_reason = "database_unhealthy", "readiness_check");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse {
                    status: HealthStatus::NotReady,
                }),
            )
        }
    }
}
