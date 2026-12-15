//! Axum transport composition.

pub mod auth;
pub mod browser_security;
pub mod browser_session;
pub mod codex_credentials;
pub mod conditional;
pub mod error;
pub mod github_connections;
pub mod github_lifecycle;
pub mod health;
pub mod organizations;
pub mod plane_connections;
pub mod plane_webhook;
pub mod project_management;
pub mod project_roles;
pub mod project_settings;
pub mod project_setup;
pub mod projects;
pub mod request_context;
pub mod secrets;
pub mod tasks;

use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Extension},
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
use tower_http::cors::{AllowOrigin, CorsLayer};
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
    router_with_auth_and_security(
        database_probe,
        proxy_policy,
        auth_state,
        browser_security::BrowserSecurityPolicy::development(),
    )
}

/// Build the complete HTTP service with an explicit environment header policy.
///
/// # Panics
///
/// Panics only if the already-validated UI origin cannot be represented as an
/// HTTP header value, which indicates an internal configuration invariant was
/// violated.
#[allow(
    clippy::too_many_lines,
    reason = "one visible composition root keeps every public/authenticated route under its exact middleware boundary"
)]
pub fn router_with_auth_and_security(
    database_probe: Arc<dyn ReadinessProbe>,
    proxy_policy: ProxyPolicy,
    auth_state: Option<AuthState>,
    browser_security_policy: browser_security::BrowserSecurityPolicy,
) -> Router {
    router_with_github_lifecycle(
        database_probe,
        proxy_policy,
        auth_state,
        browser_security_policy,
        None,
    )
}

/// Composes signed App lifecycle ingress independently of human OAuth login.
/// # Panics
/// Only if a validated UI origin cannot be represented as an HTTP header.
#[allow(
    clippy::too_many_lines,
    reason = "the visible composition root keeps every route under its exact middleware boundary"
)]
pub fn router_with_github_lifecycle(
    database_probe: Arc<dyn ReadinessProbe>,
    proxy_policy: ProxyPolicy,
    auth_state: Option<AuthState>,
    browser_security_policy: browser_security::BrowserSecurityPolicy,
    github_lifecycle: Option<github_lifecycle::GitLifecycleState>,
) -> Router {
    router_with_provider_ingress(
        database_probe,
        proxy_policy,
        auth_state,
        browser_security_policy,
        github_lifecycle,
        None,
    )
}

/// Compose provider ingress independently of browser authentication.
/// # Panics
/// Only if a validated UI origin is not representable as an HTTP header.
#[allow(
    clippy::too_many_lines,
    reason = "visible composition root preserves exact middleware boundaries"
)]
pub fn router_with_provider_ingress(
    database_probe: Arc<dyn ReadinessProbe>,
    proxy_policy: ProxyPolicy,
    auth_state: Option<AuthState>,
    browser_security_policy: browser_security::BrowserSecurityPolicy,
    github_lifecycle: Option<github_lifecycle::GitLifecycleState>,
    plane_webhook: Option<plane_webhook::PlaneWebhookState>,
) -> Router {
    let request_context_state = request_context::OAuthRequestContextState::new(
        proxy_policy,
        auth_state.clone(),
        browser_security_policy,
    );
    let health_state = HealthState::new(database_probe);
    let health_router = Router::new()
        .route("/live", get(health::liveness).fallback(method_not_allowed))
        .route(
            "/ready",
            get(health::readiness).fallback(method_not_allowed),
        )
        .with_state(health_state);
    let mut api_router = Router::new();
    if let Some(service) = github_lifecycle {
        api_router = api_router.merge(
            Router::new()
                .route(
                    "/webhooks/github",
                    post(github_lifecycle::delivery).fallback(method_not_allowed),
                )
                .layer(DefaultBodyLimit::max(1_048_576))
                .route_layer(middleware::from_fn_with_state(
                    service.clone(),
                    github_lifecycle::admission,
                ))
                .with_state(service),
        );
    }
    if let Some(auth_state) = auth_state {
        let origin = HeaderValue::from_str(&auth_state.ui_origin)
            .expect("validated UI origin is an HTTP header value");
        let cors = CorsLayer::new()
            .allow_origin(AllowOrigin::list([origin]))
            .allow_credentials(true)
            .allow_methods([
                Method::GET,
                Method::HEAD,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([
                CONTENT_TYPE,
                ORIGIN,
                browser_security::CSRF_HEADER.clone(),
                axum::http::HeaderName::from_static("x-linex-auth-completion"),
                axum::http::header::IF_MATCH,
                conditional::IDEMPOTENCY_KEY.clone(),
                axum::http::HeaderName::from_static("last-event-id"),
                conditional::ADMIN_REASON.clone(),
            ])
            .expose_headers([
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderName::from_static("x-request-id"),
                axum::http::header::ETAG,
                axum::http::HeaderName::from_static("x-linex-validation-field"),
                axum::http::HeaderName::from_static("x-linex-allowed-actions"),
                axum::http::header::LOCATION,
            ])
            .max_age(std::time::Duration::from_secs(600));
        let public_auth_router = Router::new()
            .route(
                "/connections/github/callback",
                get(github_connections::authorization::callback).fallback(method_not_allowed),
            )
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
            );
        let logout_router = Router::new()
            .route(
                "/auth/logout",
                post(auth::logout).fallback(method_not_allowed),
            )
            .layer(DefaultBodyLimit::max(1024));
        let organization_router = Router::new()
            .route(
                "/me/organizations",
                get(organizations::list_current_organizations).fallback(method_not_allowed),
            )
            .route(
                "/organizations/{organization_id}",
                get(organizations::get_organization)
                    .patch(organizations::rename_organization)
                    .fallback(method_not_allowed),
            )
            .route(
                "/organizations/{organization_id}/members",
                get(organizations::list_members)
                    .post(organizations::add_member)
                    .fallback(method_not_allowed),
            )
            .route(
                "/organizations/{organization_id}/members/{membership_id}",
                axum::routing::patch(organizations::change_member)
                    .delete(organizations::remove_member)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/configuration",
                get(organizations::admin_configuration).fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations",
                get(organizations::list_admin_organizations)
                    .post(organizations::create_organization)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}",
                get(organizations::get_admin_organization)
                    .patch(organizations::rename_admin_organization)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/suspend",
                post(organizations::suspend_organization).fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/reactivate",
                post(organizations::reactivate_organization).fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/members",
                get(organizations::list_admin_members)
                    .post(organizations::add_admin_member)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/members/{membership_id}",
                axum::routing::patch(organizations::change_admin_member)
                    .delete(organizations::remove_admin_member)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/users/{user_id}",
                get(organizations::get_admin_user).fallback(method_not_allowed),
            )
            .route(
                "/admin/users/{user_id}/suspend",
                post(organizations::suspend_user).fallback(method_not_allowed),
            )
            .route(
                "/admin/users/{user_id}/reactivate",
                post(organizations::reactivate_user).fallback(method_not_allowed),
            )
            .layer(DefaultBodyLimit::max(4 * 1024));
        let project_role_router = Router::new()
            .route(
                "/projects/{project_id}",
                get(projects::get_project).fallback(method_not_allowed),
            )
            .route(
                "/projects/{project_id}/roles",
                get(project_roles::list_project_roles)
                    .post(project_roles::add_project_role)
                    .fallback(method_not_allowed),
            )
            .route(
                "/projects/{project_id}/roles/{assignment_id}",
                axum::routing::patch(project_roles::change_project_role)
                    .delete(project_roles::remove_project_role)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/projects/{project_id}/roles",
                get(project_roles::list_admin_project_roles)
                    .post(project_roles::add_admin_project_role)
                    .fallback(method_not_allowed),
            )
            .route(
                "/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}",
                axum::routing::patch(project_roles::change_admin_project_role)
                    .delete(project_roles::remove_admin_project_role)
                    .fallback(method_not_allowed),
            )
            .layer(DefaultBodyLimit::max(4 * 1024));
        let authenticated_router = Router::new()
            .route("/me", get(auth::me).fallback(method_not_allowed))
            .route(
                "/auth/csrf-token",
                get(auth::csrf_token).fallback(method_not_allowed),
            )
            .merge(logout_router)
            .merge(organization_router)
            .merge(project_role_router)
            .merge(plane_router())
            .merge(project_management_router())
            .merge(github_router())
            .merge(codex_credentials::routes())
            .merge(secrets::routes())
            .merge(tasks::routes())
            .route_layer(middleware::from_fn_with_state(
                auth_state.clone(),
                browser_session::middleware,
            ));
        let auth_router = public_auth_router
            .merge(authenticated_router)
            .layer(cors)
            .with_state(auth_state);
        api_router = api_router.merge(auth_router);
    }
    let api_router = api_router.fallback(api_not_found);

    let mut root = Router::new();
    if let Some(service) = plane_webhook {
        root = root.merge(
            Router::new()
                .route(
                    "/webhooks/plane/{locator}",
                    post(plane_webhook::delivery).fallback(method_not_allowed),
                )
                .layer(DefaultBodyLimit::max(1_048_576))
                .route_layer(middleware::from_fn_with_state(
                    service.clone(),
                    plane_webhook::admission,
                ))
                .with_state(service),
        );
    }
    root.nest("/health", health_router)
        .route("/api/v1", any(api_not_found))
        .nest("/api/v1", api_router)
        .fallback(api_not_found)
        .layer(SetSensitiveResponseHeadersLayer::new([SET_COOKIE]))
        .layer(SetSensitiveRequestHeadersLayer::new([
            axum::http::HeaderName::from_static("x-plane-signature"),
            AUTHORIZATION,
            COOKIE,
            browser_security::CSRF_HEADER.clone(),
            conditional::IDEMPOTENCY_KEY.clone(),
            axum::http::HeaderName::from_static("last-event-id"),
            conditional::ADMIN_REASON.clone(),
        ]))
        .layer(middleware::from_fn_with_state(
            request_context_state,
            request_context::oauth_middleware,
        ))
}

fn project_management_router() -> Router<AuthState> {
    use project_management as p;
    let mut routes = Router::new();
    for (prefix, mode) in [
        (
            "/organizations/{organization_id}/projects",
            plane_connections::AccessPath::Owner,
        ),
        (
            "/admin/organizations/{organization_id}/projects",
            plane_connections::AccessPath::Administrator,
        ),
    ] {
        routes = routes.merge(
            Router::new()
                .route(
                    prefix,
                    get(p::list).post(p::create).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}"),
                    get(p::read)
                        .patch(p::edit)
                        .delete(p::delete)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/provider-choices"),
                    get(p::choices::list).fallback(method_not_allowed),
                )
                .merge(
                    Router::new()
                        .route(
                            &format!("{prefix}/{{project_id}}/settings"),
                            get(project_settings::read)
                                .patch(project_settings::replace)
                                .fallback(method_not_allowed),
                        )
                        .route(
                            &format!("{prefix}/{{project_id}}/settings/history"),
                            get(project_settings::history).fallback(method_not_allowed),
                        )
                        .layer(DefaultBodyLimit::max(400 * 1024)),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/setup"),
                    get(project_setup::read).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/setup/operations"),
                    post(project_setup::start).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/setup/operations/{{operation_id}}"),
                    get(project_setup::operation).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/setup/webhook"),
                    axum::routing::put(project_setup::replace_webhook).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/state"),
                    post(p::change_state).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/recovery"),
                    get(p::recovery).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{project_id}}/restore"),
                    post(p::restore).fallback(method_not_allowed),
                )
                .layer(Extension(mode))
                .layer(DefaultBodyLimit::max(8192)),
        );
    }
    routes
}

fn plane_router() -> Router<AuthState> {
    use plane_connections as p;
    let mut routes = Router::new();
    for (prefix, mode) in [
        (
            "/organizations/{organization_id}/connections/plane",
            p::AccessPath::Owner,
        ),
        (
            "/admin/organizations/{organization_id}/connections/plane",
            p::AccessPath::Administrator,
        ),
    ] {
        routes = routes.merge(
            Router::new()
                .route(
                    prefix,
                    get(p::list_plane_connections)
                        .post(p::create_plane_connection)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}"),
                    get(p::read_plane_connection)
                        .delete(p::remove_plane_connection)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/operations"),
                    post(p::request_plane_operation).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/operations/{{operation_id}}"),
                    get(p::read_plane_operation).fallback(method_not_allowed),
                )
                .layer(Extension(mode))
                .layer(DefaultBodyLimit::max(8192)),
        );
    }
    routes
}

fn github_router() -> Router<AuthState> {
    use github_connections as g;
    let mut routes = Router::new();
    for (prefix, mode) in [
        (
            "/organizations/{organization_id}/connections/github",
            plane_connections::AccessPath::Owner,
        ),
        (
            "/admin/organizations/{organization_id}/connections/github",
            plane_connections::AccessPath::Administrator,
        ),
    ] {
        routes = routes.merge(
            Router::new()
                .route(
                    prefix,
                    get(g::list)
                        .post(g::authorization::connect)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/discoveries"),
                    post(g::authorization::discovery::start).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/discoveries/{{discovery_id}}"),
                    get(g::authorization::discovery::read).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}"),
                    get(g::read).delete(g::remove).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/repositories"),
                    get(g::repositories).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/authorizations"),
                    post(g::authorization::refresh).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/checks"),
                    post(g::request_check).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/{{connection_id}}/operations/{{operation_id}}"),
                    get(g::operation).fallback(method_not_allowed),
                )
                .layer(Extension(mode))
                .layer(DefaultBodyLimit::max(4096)),
        );
    }
    routes
}

async fn api_not_found(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::NotFound, request_id)
}

async fn method_not_allowed(Extension(request_id): Extension<CorrelationId>) -> ApiError {
    ApiError::new(ErrorCode::MethodNotAllowed, request_id)
}
