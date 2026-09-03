//! Axum transport composition.

pub mod error;
pub mod health;
pub mod request_context;

use std::sync::Arc;

use axum::{
    Router,
    extract::Extension,
    http::header::{AUTHORIZATION, COOKIE, SET_COOKIE},
    middleware,
    routing::{any, get},
};
use health::{HealthState, ReadinessProbe};
use linex_domain::{CorrelationId, ErrorCode};
use request_context::ProxyPolicy;
use tower_http::sensitive_headers::{
    SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer,
};

use self::error::ApiError;

/// Build the complete M1.3 HTTP service without binding a network port.
pub fn router(database_probe: Arc<dyn ReadinessProbe>, proxy_policy: ProxyPolicy) -> Router {
    let health_state = HealthState::new(database_probe);
    let health_router = Router::new()
        .route("/live", get(health::liveness).fallback(method_not_allowed))
        .route(
            "/ready",
            get(health::readiness).fallback(method_not_allowed),
        )
        .with_state(health_state);
    let api_router = Router::new().fallback(api_not_found);

    Router::new()
        .nest("/health", health_router)
        .route("/api/v1", any(api_not_found))
        .nest("/api/v1", api_router)
        .fallback(api_not_found)
        .layer(SetSensitiveResponseHeadersLayer::new([SET_COOKIE]))
        .layer(SetSensitiveRequestHeadersLayer::new([
            AUTHORIZATION,
            COOKIE,
        ]))
        .layer(middleware::from_fn_with_state(
            proxy_policy,
            request_context::middleware,
        ))
}

async fn api_not_found(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::NotFound, request_id)
}

async fn method_not_allowed(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::MethodNotAllowed, request_id)
}
