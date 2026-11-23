//! Conditional project setup API, with distinct ordinary and audited admin ports.
pub mod dto;
use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{idempotency, parse_if_match, parse_reason},
    error::{ApiError, ApiErrorEnvelope},
    organizations::{admin_context, conditional_error, tenancy_error},
    plane_connections::AccessPath,
    project_management::{grant, scope, versioned},
};
use crate::auth::AuthState;
use axum::{
    Extension, Json,
    extract::{
        Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use dto::{
    ProjectSetupOperationResponse, ProjectSetupResponse, ReplaceProjectWebhookRequest,
    StartProjectSetupRequest, WebhookSetupResponse,
};
use linex_application::{
    PlatformScope, ProtocolSecret,
    connections::CredentialEncryption,
    project_setup::{
        service::{
            PlatformProjectSetupRepository, ProjectSetupRepository, ProjectSetupService,
            SetupAuthority, SetupOperationState, StartProjectSetup, validate_webhook_secret,
            webhook_secret_binding,
        },
        webhook::{
            CallbackLocator, PlatformProjectWebhookRepository, ProjectWebhookConfiguration,
            ProjectWebhookRepository, ReplaceProjectWebhook,
        },
    },
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, CredentialVersionId, ErrorCode, OrganizationId, ProjectId,
};
use std::sync::Arc;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct ProjectSetupState {
    pub repository: Arc<dyn ProjectSetupRepository>,
    pub platform_repository: Arc<dyn PlatformProjectSetupRepository>,
    pub webhooks: Arc<dyn ProjectWebhookRepository>,
    pub platform_webhooks: Arc<dyn PlatformProjectWebhookRepository>,
    pub service: Arc<ProjectSetupService>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub public_url: String,
    pub ingestion_available: bool,
}
fn configured(state: &AuthState, id: CorrelationId) -> Result<&ProjectSetupState, ApiError> {
    state
        .project_setup
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}
async fn authority(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    id: CorrelationId,
    mode: AccessPath,
    org: OrganizationId,
    project: ProjectId,
    headers: &HeaderMap,
) -> Result<SetupAuthority, ApiError> {
    Ok(match mode {
        AccessPath::Owner => {
            SetupAuthority::Project(grant(state, browser, id, org, project).await?)
        }
        AccessPath::Administrator => SetupAuthority::Administrator {
            context: admin_context(state, browser, id, PlatformScope::Organization(org)).await?,
            reason: parse_reason(headers).map_err(|e| conditional_error(e, id))?,
            project,
        },
    })
}
fn locator(state: &AuthState, id: CorrelationId) -> Result<CallbackLocator, ApiError> {
    let bytes = state
        .random
        .bytes(32)
        .map_err(|_| ApiError::new(ErrorCode::ServiceUnavailable, id))?;
    Ok(CallbackLocator::new(bytes.expose().try_into().map_err(
        |_| ApiError::new(ErrorCode::InternalError, id),
    )?))
}
fn webhook(value: ProjectWebhookConfiguration, state: &ProjectSetupState) -> WebhookSetupResponse {
    WebhookSetupResponse {
        revision: value.project_revision.get(),
        callback_url: value.locator.map(|v| {
            format!(
                "{}/webhooks/plane/{}",
                state.public_url.trim_end_matches('/'),
                URL_SAFE_NO_PAD.encode(v.bytes())
            )
        }),
        secret_number: value.secret_number.map(linex_domain::Revision::get),
        replaced_at: value.replaced_at.map(|v| v.to_string()),
        last_authenticated_at: value.last_authenticated_at.map(|v| v.to_string()),
        ingestion_available: state.ingestion_available,
    }
}
fn spawn(state: &ProjectSetupState, authority: SetupAuthority, id: ConnectionOperationId) {
    let service = state.service.clone();
    tokio::spawn(async move {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(75),
            service.run(authority, id),
        )
        .await;
    });
}
#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/setup",operation_id="read_project_setup",tag="project-setup",params(("organization_id"=String,Path),("project_id"=String,Path)),responses((status=200,body=ProjectSetupResponse),(status=403,body=ApiErrorEnvelope),(status=404,body=ApiErrorEnvelope)))]
/// # Errors
/// Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
pub async fn read(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, project) = scope(path, id)?;
    let setup = configured(&state, id)?;
    let a = authority(&state, &browser, id, mode, org, project, &headers).await?;
    let overview = match a {
        SetupAuthority::Project(g) => setup.repository.overview(g).await,
        SetupAuthority::Administrator {
            context,
            reason,
            project,
        } => {
            setup
                .platform_repository
                .overview_as_admin(context, reason, project)
                .await
        }
    }
    .map_err(|e| tenancy_error(e, id))?;
    let response = ProjectSetupResponse {
        github: overview.github.map(Into::into),
        github_error: overview.github_error.map(|e| e.as_str().into()),
        webhook: webhook(overview.webhook, setup),
        latest_operation: overview.latest_operation.map(Into::into),
        observed_at: overview.observed_at.map(|v| v.to_string()),
        observation_current: overview.observation_current,
        plane: overview.plane.map(Into::into),
    };
    let rev = response.webhook.revision;
    Ok(versioned(response, rev, StatusCode::OK))
}
#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations",operation_id="start_project_setup",tag="project-setup",params(("organization_id"=String,Path),("project_id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),request_body=StartProjectSetupRequest,responses((status=202,body=ProjectSetupOperationResponse),(status=400,body=ApiErrorEnvelope),(status=412,body=ApiErrorEnvelope),(status=428,body=ApiErrorEnvelope)))]
/// # Errors
/// Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
pub async fn start(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<StartProjectSetupRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ProjectSetupOperationResponse>), ApiError> {
    let (org, project) = scope(path, id)?;
    let setup = configured(&state, id)?;
    let _ = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    let a = authority(&state, &browser, id, mode, org, project, &headers).await?;
    let command = StartProjectSetup {
        expected,
        idempotency: idempotency(&headers, b"project-setup", &[])
            .map_err(|e| conditional_error(e, id))?,
        initial_locator: locator(&state, id)?,
    };
    let op = match a.clone() {
        SetupAuthority::Project(g) => setup.repository.start(g, command).await,
        SetupAuthority::Administrator {
            context,
            reason,
            project,
        } => {
            setup
                .platform_repository
                .start_as_admin(context, reason, project, command)
                .await
        }
    }
    .map_err(|e| tenancy_error(e, id))?;
    spawn(setup, a, op.id);
    Ok((StatusCode::ACCEPTED, Json(op.into())))
}
#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}",operation_id="read_project_setup_operation",tag="project-setup",params(("organization_id"=String,Path),("project_id"=String,Path),("operation_id"=String,Path)),responses((status=200,body=ProjectSetupOperationResponse),(status=404,body=ApiErrorEnvelope)))]
/// # Errors
/// Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
pub async fn operation(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Json<ProjectSetupOperationResponse>, ApiError> {
    let Path((org, project, op)) = path.map_err(|_| ApiError::new(ErrorCode::NotFound, id))?;
    let (org, project) = scope(Ok(Path((org, project))), id)?;
    let op: ConnectionOperationId = op
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))?;
    let setup = configured(&state, id)?;
    let a = authority(&state, &browser, id, mode, org, project, &headers).await?;
    let op = match a.clone() {
        SetupAuthority::Project(g) => setup.repository.operation(g, op).await,
        SetupAuthority::Administrator {
            context,
            reason,
            project,
        } => {
            setup
                .platform_repository
                .operation_as_admin(context, reason, project, op)
                .await
        }
    }
    .map_err(|e| tenancy_error(e, id))?;
    if matches!(
        op.state,
        SetupOperationState::Pending | SetupOperationState::Running
    ) {
        spawn(setup, a, op.id);
    }
    Ok(Json(op.into()))
}
#[utoipa::path(put,path="/api/v1/organizations/{organization_id}/projects/{project_id}/setup/webhook",operation_id="replace_project_webhook",tag="project-setup",params(("organization_id"=String,Path),("project_id"=String,Path),("If-Match"=String,Header)),request_body=ReplaceProjectWebhookRequest,responses((status=200,body=WebhookSetupResponse),(status=400,body=ApiErrorEnvelope),(status=422,body=ApiErrorEnvelope),(status=412,body=ApiErrorEnvelope),(status=428,body=ApiErrorEnvelope)))]
/// # Errors
/// Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
pub async fn replace_webhook(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<ReplaceProjectWebhookRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, project) = scope(path, id)?;
    let setup = configured(&state, id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    let Json(mut body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let plaintext = Zeroizing::new(std::mem::take(&mut body.secret));
    let secret = validate_webhook_secret(ProtocolSecret::new(plaintext.as_bytes().to_vec()))
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, id))?;
    let a = authority(&state, &browser, id, mode, org, project, &headers).await?;
    let version_id = CredentialVersionId::generate();
    let envelope = setup
        .encryption
        .encrypt(webhook_secret_binding(org, project, version_id), &secret)
        .map_err(|_| ApiError::new(ErrorCode::ServiceUnavailable, id))?;
    let command = ReplaceProjectWebhook {
        expected,
        version_id,
        envelope,
        initial_locator: locator(&state, id)?,
    };
    let value = match a {
        SetupAuthority::Project(g) => setup.webhooks.replace_webhook(g, command).await,
        SetupAuthority::Administrator {
            context,
            reason,
            project,
        } => {
            setup
                .platform_webhooks
                .replace_webhook_as_admin(context, reason, project, command)
                .await
        }
    }
    .map_err(|e| tenancy_error(e, id))?;
    let rev = value.project_revision.get();
    Ok(versioned(webhook(value, setup), rev, StatusCode::OK))
}
