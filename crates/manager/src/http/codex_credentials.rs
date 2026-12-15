//! Organization credential actions and the safe project-scoped health view.
mod device_runner;

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Path, Request, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use linex_application::{
    ProtocolSecret, ViewProjectCredentialHealth, authorize_project,
    codex_credentials::{
        ActiveCredential, CredentialMetadata, CredentialStatus, DeviceAttempt, DeviceLease,
        service::{CodexCredentialService, CredentialFailure},
    },
    connections::{ConnectionAuthority, ConnectionHealth},
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, ErrorCode, OrganizationId, ProjectId, UtcTimestamp,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use utoipa::ToSchema;
use zeroize::Zeroize;

use crate::{auth::AuthState, codex_auth::DEVICE_URL};

use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{idempotency, parse_if_match, parse_reason},
    error::ApiError,
    method_not_allowed,
    organizations::{
        admin_context, authenticated, conditional_error, owner_context, tenancy_error,
    },
    plane_connections::AccessPath,
    request_context::{ForwardedScheme, RequestMetadata},
};

#[derive(Clone)]
pub struct CodexApi {
    service: Arc<CodexCredentialService>,
    replica: ConnectionOperationId,
    stopped: watch::Receiver<bool>,
    device_available: bool,
}

impl CodexApi {
    #[must_use]
    pub fn new(
        service: CodexCredentialService,
        stopped: watch::Receiver<bool>,
        device_available: bool,
    ) -> Self {
        Self {
            service: Arc::new(service),
            replica: ConnectionOperationId::generate(),
            stopped,
            device_available,
        }
    }
}

pub(super) fn routes() -> Router<AuthState> {
    let mut routes = Router::new().route(
        "/organizations/{organization_id}/projects/{project_id}/codex-health",
        get(project_health).fallback(method_not_allowed),
    );
    for (prefix, mode) in [
        (
            "/organizations/{organization_id}/credentials/codex",
            AccessPath::Owner,
        ),
        (
            "/admin/organizations/{organization_id}/credentials/codex",
            AccessPath::Administrator,
        ),
    ] {
        routes = routes.merge(
            Router::new()
                .route(
                    prefix,
                    get(read)
                        .merge(patch(connect_key).layer(middleware::from_fn(require_tls)))
                        .delete(remove)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/test"),
                    post(test_credential).fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/device-attempts"),
                    get(latest_attempt)
                        .post(start_device)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{prefix}/device-attempts/{{attempt_id}}"),
                    get(read_attempt).fallback(method_not_allowed),
                )
                .layer(DefaultBodyLimit::max(32 * 1024))
                .layer(Extension(mode)),
        );
    }
    routes
}

pub(super) async fn require_tls(
    Extension(id): Extension<CorrelationId>,
    request: Request,
    next: Next,
) -> Response {
    if request
        .extensions()
        .get::<RequestMetadata>()
        .is_some_and(|metadata| {
            metadata.peer_is_trusted_proxy
                && metadata.forwarded_scheme == Some(ForwardedScheme::Https)
        })
    {
        next.run(request).await
    } else {
        ApiError::new(ErrorCode::Forbidden, id).into_response()
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CodexApiKeyRequest {
    #[schema(write_only, min_length = 12, max_length = 4096)]
    api_key: String,
}

impl Drop for CodexApiKeyRequest {
    fn drop(&mut self) {
        self.api_key.zeroize();
    }
}

#[derive(Serialize, ToSchema)]
pub struct CodexHealthResponse {
    kind: &'static str,
    last_four: Option<String>,
    masked_identity: Option<String>,
    plan: Option<String>,
    health: &'static str,
    #[schema(value_type = String, format = "date-time")]
    checked_at: UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    last_success_at: Option<UtcTimestamp>,
    used_percent: Option<u8>,
    #[schema(value_type = Option<String>, format = "date-time")]
    resets_at: Option<UtcTimestamp>,
}

#[derive(Serialize, ToSchema)]
pub struct CodexCredentialResponse {
    revision: i64,
    credential: Option<CodexHealthResponse>,
    device_login_available: bool,
}

#[derive(Serialize, ToSchema)]
pub struct CodexDeviceAttemptResponse {
    #[schema(value_type = String, format = "uuid")]
    id: ConnectionOperationId,
    state: &'static str,
    #[schema(value_type = String, format = "date-time")]
    expires_at: UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    finished_at: Option<UtcTimestamp>,
    error_code: Option<String>,
    verification_url: Option<&'static str>,
    user_code: Option<String>,
    credential_url: Option<String>,
}

impl Drop for CodexDeviceAttemptResponse {
    fn drop(&mut self) {
        if let Some(code) = &mut self.user_code {
            code.zeroize();
        }
    }
}

fn service(state: &AuthState, id: CorrelationId) -> Result<&CodexApi, ApiError> {
    state
        .codex_credentials
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}

fn resource<T: std::str::FromStr>(input: &str, id: CorrelationId) -> Result<T, ApiError> {
    input
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}

fn path<T>(input: Result<Path<T>, PathRejection>, id: CorrelationId) -> Result<T, ApiError> {
    input
        .map(|Path(path)| path)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}

pub(super) async fn authority(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    org: OrganizationId,
    mode: AccessPath,
    headers: &HeaderMap,
    id: CorrelationId,
) -> Result<ConnectionAuthority, ApiError> {
    match mode {
        AccessPath::Owner => Ok(ConnectionAuthority::Owner(
            owner_context(state, browser, id, org).await?,
        )),
        AccessPath::Administrator => Ok(ConnectionAuthority::Administrator {
            reason: parse_reason(headers).map_err(|error| conditional_error(error, id))?,
            context: admin_context(
                state,
                browser,
                id,
                linex_application::PlatformScope::Organization(org),
            )
            .await?,
        }),
    }
}

fn credential_error(error: CredentialFailure, id: CorrelationId) -> ApiError {
    match error {
        CredentialFailure::Storage(linex_application::TenancyFailure::InvalidInput) => {
            ApiError::with_validation_field(id, "api_key")
        }
        CredentialFailure::Storage(error) => tenancy_error(error, id),
        CredentialFailure::Provider(failure) => ApiError::new(
            match failure {
                ConnectionHealth::Denied | ConnectionHealth::Missing => {
                    ErrorCode::CredentialUnhealthy
                }
                ConnectionHealth::RateLimited => ErrorCode::ProviderRateLimited,
                _ => ErrorCode::ServiceUnavailable,
            },
            id,
        ),
    }
}

fn status(
    result: CredentialStatus,
    device_login_available: bool,
    id: CorrelationId,
) -> Result<Response, ApiError> {
    let revision = result.revision;
    let credential = result.current.map(health_metadata);
    let mut response = Json(CodexCredentialResponse {
        revision,
        credential,
        device_login_available,
    })
    .into_response();
    let etag = HeaderValue::from_str(&format!("\"rev-{revision}\""))
        .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    response.headers_mut().insert(header::ETAG, etag);
    Ok(response)
}

fn health_metadata(active: ActiveCredential) -> CodexHealthResponse {
    let kind = active.metadata.kind().as_str();
    let (last_four, masked_identity, plan) = match active.metadata {
        CredentialMetadata::ApiKey { last_four } => (Some(last_four), None, None),
        CredentialMetadata::ChatGpt {
            masked_identity,
            plan,
        } => (None, Some(masked_identity), Some(plan)),
    };
    CodexHealthResponse {
        kind,
        last_four,
        masked_identity,
        plan,
        health: active.health.as_str(),
        checked_at: active.checked_at,
        last_success_at: active.last_success_at,
        used_percent: active.rate.used_percent,
        resets_at: active.rate.resets_at,
    }
}

fn attempt_response(
    api: &CodexApi,
    org: OrganizationId,
    mode: AccessPath,
    attempt: DeviceAttempt,
    id: CorrelationId,
) -> Result<CodexDeviceAttemptResponse, ApiError> {
    let code = api
        .service
        .open_challenge(org, &attempt)
        .map_err(|error| tenancy_error(error, id))?;
    let user_code = code
        .as_ref()
        .and_then(|code| code.secret().expose_text().ok())
        .map(str::to_owned);
    let credential_url = (attempt.state
        == linex_application::codex_credentials::DeviceState::Connected)
        .then(|| {
            let prefix = match mode {
                AccessPath::Owner => "",
                AccessPath::Administrator => "/admin",
            };
            format!("/api/v1{prefix}/organizations/{org}/credentials/codex")
        });
    Ok(CodexDeviceAttemptResponse {
        id: attempt.id,
        state: attempt.state.as_str(),
        expires_at: attempt.expires_at,
        finished_at: attempt.finished_at,
        error_code: attempt.error_code,
        verification_url: user_code.as_ref().map(|_| DEVICE_URL),
        user_code,
        credential_url,
    })
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/credentials/codex", tag = "credentials", operation_id = "readCodexCredential",
    params(("organization_id" = String, Path)), responses((status = 200, body = CodexCredentialResponse)))]
pub(crate) async fn read(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let api = service(&state, id)?;
    let result = api
        .service
        .repository
        .credential_status(access)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    status(result, api.device_available, id)
}

#[utoipa::path(patch, path = "/api/v1/organizations/{organization_id}/credentials/codex", tag = "credentials", operation_id = "connectCodexApiKey",
    params(("organization_id" = String, Path)), request_body = CodexApiKeyRequest,
    responses((status = 200, body = CodexCredentialResponse), (status = 422, body = super::error::ApiErrorEnvelope), (status = 429, body = super::error::ApiErrorEnvelope)))]
pub(crate) async fn connect_key(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<CodexApiKeyRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let Json(mut body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let key = ProtocolSecret::new(std::mem::take(&mut body.api_key).into_bytes());
    let api = service(&state, id)?;
    let result = api
        .service
        .connect_api_key(access, expected.get(), key)
        .await
        .map_err(|error| credential_error(error, id))?;
    status(result, api.device_available, id)
}

#[utoipa::path(post, path = "/api/v1/organizations/{organization_id}/credentials/codex/test", tag = "credentials", operation_id = "testCodexCredential",
    params(("organization_id" = String, Path)), responses((status = 200, body = CodexCredentialResponse)))]
pub(crate) async fn test_credential(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let api = service(&state, id)?;
    let result = api
        .service
        .test(access, expected.get())
        .await
        .map_err(|error| credential_error(error, id))?;
    status(result, api.device_available, id)
}

#[utoipa::path(delete, path = "/api/v1/organizations/{organization_id}/credentials/codex", tag = "credentials", operation_id = "removeCodexCredential",
    params(("organization_id" = String, Path)), responses((status = 200, body = CodexCredentialResponse)))]
pub(crate) async fn remove(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let api = service(&state, id)?;
    let result = api
        .service
        .repository
        .remove_credential(access, expected.get())
        .await
        .map_err(|error| tenancy_error(error, id))?;
    status(result, api.device_available, id)
}

#[utoipa::path(post, path = "/api/v1/organizations/{organization_id}/credentials/codex/device-attempts", tag = "credentials", operation_id = "startCodexDeviceAttempt",
    params(("organization_id" = String, Path)), responses((status = 202, body = CodexDeviceAttemptResponse)))]
pub(crate) async fn start_device(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<CodexDeviceAttemptResponse>), ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let api = service(&state, id)?;
    if !api.device_available || *api.stopped.borrow() {
        return Err(ApiError::new(ErrorCode::ServiceUnavailable, id));
    }
    let mut canonical = expected.get().to_be_bytes().to_vec();
    canonical.extend_from_slice(access.audit_reason().unwrap_or_default().as_bytes());
    let replay = idempotency(&headers, b"codex-device-attempt", &canonical)
        .map_err(|error| conditional_error(error, id))?;
    let lease = DeviceLease {
        attempt: ConnectionOperationId::generate(),
        owner: api.replica,
    };
    let admission = api
        .service
        .repository
        .start_device_attempt(access.clone(), expected.get(), lease, replay)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    if admission.started {
        tokio::spawn(api.clone().run_attempt(access, lease));
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(attempt_response(api, org, mode, admission.attempt, id)?),
    ))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/credentials/codex/device-attempts", tag = "credentials", operation_id = "latestCodexDeviceAttempt",
    params(("organization_id" = String, Path)), responses((status = 200, body = Option<CodexDeviceAttemptResponse>)))]
pub(crate) async fn latest_attempt(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Json<Option<CodexDeviceAttemptResponse>>, ApiError> {
    let org = resource(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let api = service(&state, id)?;
    let attempt = api
        .service
        .repository
        .device_attempt(access, None)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(Json(
        attempt
            .map(|attempt| attempt_response(api, org, mode, attempt, id))
            .transpose()?,
    ))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}", tag = "credentials", operation_id = "readCodexDeviceAttempt",
    params(("organization_id" = String, Path), ("attempt_id" = String, Path)), responses((status = 200, body = CodexDeviceAttemptResponse)))]
pub(crate) async fn read_attempt(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    route: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Json<CodexDeviceAttemptResponse>, ApiError> {
    let (org, attempt) = path(route, id)?;
    let org = resource(&org, id)?;
    let attempt = resource(&attempt, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let api = service(&state, id)?;
    let result = api
        .service
        .repository
        .device_attempt(access, Some(attempt))
        .await
        .map_err(|error| tenancy_error(error, id))?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, id))?;
    Ok(Json(attempt_response(api, org, mode, result, id)?))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/projects/{project_id}/codex-health", tag = "credentials", operation_id = "readProjectCodexHealth",
    params(("organization_id" = String, Path), ("project_id" = String, Path)), responses((status = 200, body = Option<CodexHealthResponse>)))]
pub(crate) async fn project_health(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    route: Result<Path<(String, String)>, PathRejection>,
) -> Result<Json<Option<CodexHealthResponse>>, ApiError> {
    let (org, project) = path(route, id)?;
    let org: OrganizationId = resource(&org, id)?;
    let project: ProjectId = resource(&project, id)?;
    let repository = state
        .project_authorization
        .as_deref()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?;
    let grant = authorize_project::<ViewProjectCredentialHealth>(
        repository,
        authenticated(&browser, id),
        project,
    )
    .await
    .map_err(|error| tenancy_error(error, id))?;
    if grant.scope().organization_id() != org {
        return Err(ApiError::new(ErrorCode::NotFound, id));
    }
    let api = service(&state, id)?;
    let result = api
        .service
        .repository
        .project_credential_status(grant)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(Json(result.current.map(health_metadata)))
}
