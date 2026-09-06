//! Axum transport composition.

pub mod auth;
pub mod error;
pub mod health;
pub mod request_context;

use std::sync::Arc;

use axum::{
    Router,
    extract::Extension,
    http::{
        HeaderValue, Method,
        header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN, SET_COOKIE},
    },
    middleware,
    routing::{any, get, post},
};
use health::{HealthState, ReadinessProbe};
use linex_domain::{CorrelationId, ErrorCode};
use request_context::ProxyPolicy;
use tower_http::cors::CorsLayer;
use tower_http::sensitive_headers::{
    SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer,
};

use crate::auth::AuthState;

use self::error::ApiError;

/// Build the complete M1.3 HTTP service without binding a network port.
pub fn router(database_probe: Arc<dyn ReadinessProbe>, proxy_policy: ProxyPolicy) -> Router {
    router_with_auth(database_probe, proxy_policy, None)
}

/// Build the complete HTTP service, optionally enabling configured OAuth routes.
///
/// # Panics
///
/// Panics only if the already-validated UI origin cannot be represented as an
/// HTTP header value, which indicates an internal configuration invariant was
/// violated.
pub fn router_with_auth(
    database_probe: Arc<dyn ReadinessProbe>,
    proxy_policy: ProxyPolicy,
    auth_state: Option<AuthState>,
) -> Router {
    let request_context_state =
        request_context::OAuthRequestContextState::new(proxy_policy, auth_state.clone());
    let health_state = HealthState::new(database_probe);
    let health_router = Router::new()
        .route("/live", get(health::liveness).fallback(method_not_allowed))
        .route(
            "/ready",
            get(health::readiness).fallback(method_not_allowed),
        )
        .with_state(health_state);
    let mut api_router = Router::new();
    if let Some(auth_state) = auth_state {
        let origin = HeaderValue::from_str(&auth_state.ui_origin)
            .expect("validated UI origin is an HTTP header value");
        let cors = CorsLayer::new()
            .allow_origin(origin)
            .allow_credentials(true)
            .allow_methods([Method::GET, Method::POST])
            .allow_headers([
                CONTENT_TYPE,
                ORIGIN,
                axum::http::HeaderName::from_static("x-linex-auth-completion"),
            ])
            .expose_headers([
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderName::from_static("x-request-id"),
            ]);
        let auth_router = Router::new()
            .route(
                "/auth/github/authorizations",
                post(auth::create_authorization).fallback(method_not_allowed),
            )
            .route(
                "/auth/github/callback",
                get(auth::callback).fallback(method_not_allowed),
            )
            .route(
                "/auth/github/completion",
                post(auth::consume_completion).fallback(method_not_allowed),
            )
            .route("/me", get(auth::me).fallback(method_not_allowed))
            .layer(cors)
            .with_state(auth_state);
        api_router = api_router.merge(auth_router);
    }
    let api_router = api_router.fallback(api_not_found);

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
            request_context_state,
            request_context::oauth_middleware,
        ))
}

async fn api_not_found(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::NotFound, request_id)
}

async fn method_not_allowed(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::MethodNotAllowed, request_id)
}
