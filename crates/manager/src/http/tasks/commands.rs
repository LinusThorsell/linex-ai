use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::workflow::{
    CommandRecord, WorkflowFailure,
    operations::{
        BrowserTaskOperations, PlatformBrowserTaskOperations, PlatformTaskOperationQueries,
        TaskOperationQueries, TaskOperationState,
    },
    plane_refresh::BrowserPlaneCommand,
    queries::TaskBrowserSession,
    transitions::{CommandFacts, TaskCommandCapability},
};
use linex_application::{
    PlatformAdminContext, PlatformScope, ProjectCapability, authorize_project_as_admin,
};
use linex_domain::{
    AdministrativeReason, CorrelationId, DomainEventId, ErrorCode, OrganizationId, TaskId,
    UtcTimestamp,
    workflow::{HistoryError, TaskLifecycle, WorkflowOrigin, task::BranchRecovery},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{
    ApiError, ApiErrorEnvelope, AuthState, AuthenticatedBrowser, api, internal, invalid,
    method_not_allowed, path, task_grant, workflow_error,
};
use crate::http::{
    browser_session::session_verifier,
    conditional::{idempotency, parse_if_match, parse_reason},
    organizations::{admin_context, conditional_error, tenancy_error},
};

#[derive(Clone, Copy)]
pub(crate) struct AdministrativeTaskRoutes;

pub(super) fn routes() -> Router<AuthState> {
    route_set("/organizations/{organization_id}/tasks/{task_id}").merge(
        route_set("/admin/organizations/{organization_id}/tasks/{task_id}")
            .route_layer(Extension(AdministrativeTaskRoutes)),
    )
}

fn route_set(prefix: &str) -> Router<AuthState> {
    Router::new()
        .route(
            &format!("{prefix}/commands/cancel"),
            post(cancel).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/merge"),
            post(merge).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/start"),
            post(start).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/continue"),
            post(continue_task).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/steer"),
            post(steer).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/retry"),
            post(retry).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/commands/restart"),
            post(restart).fallback(method_not_allowed),
        )
        .route(
            &format!("{prefix}/operations/{{operation_id}}"),
            get(operation).fallback(method_not_allowed),
        )
        .layer(DefaultBodyLimit::max(40 * 1024))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskStateCommandRequest {
    pub expected_state: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeTaskRequest {
    pub expected_state: String,
    pub expected_head: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SteerTaskRequest {
    pub expected_state: String,
    pub instruction: String,
}

struct TaskCommandIntent {
    expected_state: TaskLifecycle,
    expected_head: Option<String>,
    instruction: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct TaskAcceptanceResponse {
    #[schema(value_type = String, format = "uuid")]
    pub operation_id: DomainEventId,
    pub accepted_revision: i64,
    pub operation_url: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskOperationStatusResponse {
    Accepted,
    Applied,
    Failed,
    Superseded,
}

#[derive(Serialize, ToSchema)]
pub struct TaskOperationResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: DomainEventId,
    pub kind: &'static str,
    pub state: TaskOperationStatusResponse,
    pub accepted_revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub accepted_at: UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub settled_at: Option<UtcTimestamp>,
    pub error_code: Option<&'static str>,
    pub task_url: String,
}

macro_rules! state_command {
    ($handler:ident, $path:literal, $id:literal, $capability:path $(, $limited:literal)?) => {
#[utoipa::path(post, path = $path, tag = "tasks", operation_id = $id,
    params(("organization_id" = String, Path), ("task_id" = String, Path),
        ("If-Match" = String, Header), ("Idempotency-Key" = String, Header), ("X-CSRF-Token" = String, Header)),
    request_body = TaskStateCommandRequest,
    responses((status = 202, body = TaskAcceptanceResponse, headers(("Location" = String))),
        (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 409, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 412, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 428, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)
        $(, (status = $limited, body = ApiErrorEnvelope, headers(("Retry-After" = String))))?))]
pub(crate) async fn $handler(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    admin_route: Option<Extension<AdministrativeTaskRoutes>>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<TaskStateCommandRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, request)?;
    let Json(body) = body.map_err(|_| invalid(request))?;
    let expected_state =
        TaskLifecycle::parse(&body.expected_state).map_err(|_| invalid(request))?;
    submit::<$capability>(
        &state,
        &browser,
        request,
        (org, task),
        &headers,
        admin_route.is_some(),
        TaskCommandIntent {
            expected_state,
            expected_head: None,
            instruction: None,
        },
    )
    .await
}
    };
}

state_command!(
    cancel,
    "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/cancel",
    "cancel_task",
    linex_application::CancelTask
);
state_command!(
    start,
    "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/start",
    "start_task",
    linex_application::StartTask,
    429
);
state_command!(
    continue_task,
    "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/continue",
    "continue_task",
    linex_application::StartTask,
    429
);
state_command!(
    retry,
    "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/retry",
    "retry_task",
    linex_application::RetryTask,
    429
);
state_command!(
    restart,
    "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/restart",
    "restart_task",
    linex_application::RestartTask,
    429
);

#[utoipa::path(post, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/merge", tag = "tasks", operation_id = "request_task_merge",
    params(("organization_id" = String, Path), ("task_id" = String, Path),
        ("If-Match" = String, Header), ("Idempotency-Key" = String, Header), ("X-CSRF-Token" = String, Header)),
    request_body = MergeTaskRequest,
    responses((status = 202, body = TaskAcceptanceResponse, headers(("Location" = String))),
        (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 409, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 412, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 428, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn merge(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    admin_route: Option<Extension<AdministrativeTaskRoutes>>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<MergeTaskRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, request)?;
    let Json(body) = body.map_err(|_| invalid(request))?;
    let expected_state =
        TaskLifecycle::parse(&body.expected_state).map_err(|_| invalid(request))?;
    submit::<linex_application::RequestMerge>(
        &state,
        &browser,
        request,
        (org, task),
        &headers,
        admin_route.is_some(),
        TaskCommandIntent {
            expected_state,
            expected_head: Some(body.expected_head),
            instruction: None,
        },
    )
    .await
}

#[utoipa::path(post, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/steer", tag = "tasks", operation_id = "steer_task",
    params(("organization_id" = String, Path), ("task_id" = String, Path),
        ("If-Match" = String, Header), ("Idempotency-Key" = String, Header), ("X-CSRF-Token" = String, Header)),
    request_body = SteerTaskRequest,
    responses((status = 202, body = TaskAcceptanceResponse, headers(("Location" = String))),
        (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 409, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 412, body = ApiErrorEnvelope, headers(("ETag" = String), ("X-Linex-Allowed-Actions" = String))),
        (status = 429, body = ApiErrorEnvelope, headers(("Retry-After" = String))),
        (status = 428, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn steer(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    admin_route: Option<Extension<AdministrativeTaskRoutes>>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<SteerTaskRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, request)?;
    let Json(body) = body.map_err(|_| invalid(request))?;
    let expected_state =
        TaskLifecycle::parse(&body.expected_state).map_err(|_| invalid(request))?;
    let instruction = normalize_instruction(&body.instruction).ok_or_else(|| invalid(request))?;
    submit::<linex_application::SteerTask>(
        &state,
        &browser,
        request,
        (org, task),
        &headers,
        admin_route.is_some(),
        TaskCommandIntent {
            expected_state,
            expected_head: None,
            instruction: Some(instruction),
        },
    )
    .await
}

fn normalize_instruction(value: &str) -> Option<String> {
    if value.len() > 32 * 1024 {
        return None;
    }
    let normalized = value.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    if trimmed.is_empty()
        || normalized
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

async fn submit<C: TaskCommandCapability + ProjectCapability>(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request: CorrelationId,
    (org, task): (OrganizationId, TaskId),
    headers: &HeaderMap,
    admin_route: bool,
    intent: TaskCommandIntent,
) -> Result<Response, ApiError> {
    let expected = parse_if_match(headers).map_err(|error| conditional_error(error, request))?;
    let canonical = serde_json::to_vec(&(
        org,
        task,
        expected.get(),
        intent.expected_state.as_str(),
        intent.expected_head.as_deref(),
        intent.instruction.as_deref(),
    ))
    .map_err(|_| internal(request))?;
    let operation = format!("task.{}.v1", C::KIND.as_str());
    let key = idempotency(headers, operation.as_bytes(), &canonical)
        .map_err(|error| conditional_error(error, request))?;
    let task_api = api(state, request)?;
    let admin = administrator(state, browser, request, org, headers, admin_route).await?;
    let grant = if let Some((admin, reason)) = admin.as_ref() {
        let task_detail = task_api
            .platform_queries
            .task_as_admin(*admin, reason.clone(), task)
            .await
            .map_err(|failure| workflow_error(failure, request))?;
        let authorization = state
            .platform_project_authorization
            .as_deref()
            .ok_or_else(|| super::availability_error(request))?;
        authorize_project_as_admin::<C>(
            authorization,
            *admin,
            task_detail.task.operational.status.project_id,
        )
        .await
        .map_err(|failure| tenancy_error(failure, request))?
    } else {
        task_grant::<C>(state, browser, request, org, task).await?
    };
    let record = CommandRecord {
        id: DomainEventId::generate(),
        task_id: task,
        expected_revision: expected,
        origin: WorkflowOrigin::Ui,
        kind: C::KIND,
        source_id: format!(
            "{}:{}",
            grant.actor_user_id(),
            URL_SAFE_NO_PAD.encode(key.key_hash)
        ),
        source_version: Some("browser-v1".to_owned()),
        provider_actor_id: None,
        delivery_id: None,
        fingerprint: key.request_fingerprint,
        instruction: intent.instruction,
        head_sha: intent.expected_head,
    };
    let verifier = session_verifier(state, headers)
        .map_err(|_| ApiError::new(ErrorCode::AuthenticationRequired, request))?;
    let result = execute_browser(
        task_api,
        BrowserPlaneCommand {
            grant,
            command: record,
            expected_state: intent.expected_state,
            session: TaskBrowserSession {
                id: browser.0.id,
                verifier,
            },
            administrative_reason: admin.as_ref().map(|(_, reason)| reason.clone()),
        },
    )
    .await;
    let receipt = match result {
        Ok(receipt) => receipt,
        Err(WorkflowFailure::IdempotencyConflict) => {
            return Err(ApiError::new(ErrorCode::IdempotencyKeyReused, request));
        }
        Err(
            failure @ (WorkflowFailure::Conflict
            | WorkflowFailure::PrerequisiteUnavailable
            | WorkflowFailure::RestartRequired
            | WorkflowFailure::StaleObservation
            | WorkflowFailure::History(HistoryError::Stale)),
        ) => {
            return conflict_response(
                state,
                browser,
                request,
                (org, task),
                admin.as_ref(),
                failure,
            )
            .await;
        }
        Err(failure) => return Err(workflow_error(failure, request)),
    };
    accepted_response(org, task, admin_route, receipt, request)
}

async fn execute_browser<C: TaskCommandCapability>(
    api: &super::TaskApi,
    input: BrowserPlaneCommand<C>,
) -> Result<linex_application::workflow::transitions::CommandReceipt, WorkflowFailure> {
    let result = if let Some(reason) = &input.administrative_reason {
        api.persistence
            .execute_browser_command_as_admin(
                input.grant,
                reason.clone(),
                input.command.clone(),
                input.expected_state,
            )
            .await
    } else {
        api.persistence
            .execute_browser_command(
                input.grant,
                input.command.clone(),
                input.expected_state,
                CommandFacts {
                    ticket: None,
                    branch: BranchRecovery::Unknown,
                },
            )
            .await
    };
    match (result, &api.plane_refresh) {
        (Err(WorkflowFailure::PrerequisiteUnavailable), Some(refresh)) => {
            refresh
                .refresh_and_submit(api.persistence.clone(), input)
                .await
        }
        (result, _) => result,
    }
}

async fn conflict_response(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request: CorrelationId,
    (org, task): (OrganizationId, TaskId),
    admin: Option<&(PlatformAdminContext, AdministrativeReason)>,
    failure: WorkflowFailure,
) -> Result<Response, ApiError> {
    let task_api = api(state, request)?;
    let error = workflow_error(failure, request);
    let current = if let Some((admin, reason)) = admin {
        task_api
            .platform_queries
            .task_as_admin(*admin, reason.clone(), task)
            .await
    } else {
        let grant = task_grant(state, browser, request, org, task).await?;
        task_api.queries.developer_task(grant, task).await
    }
    .map_err(|failure| workflow_error(failure, request))?;
    let actions = current
        .task
        .allowed_actions
        .iter()
        .copied()
        .map(linex_domain::workflow::TaskCommandKind::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let mut response = super::etag(error, current.task.operational.status.revision);
    response.headers_mut().insert(
        HeaderName::from_static("x-linex-allowed-actions"),
        HeaderValue::from_str(&actions).map_err(|_| internal(request))?,
    );
    Ok(response)
}

fn accepted_response(
    org: OrganizationId,
    task: TaskId,
    admin_route: bool,
    receipt: linex_application::workflow::transitions::CommandReceipt,
    request: CorrelationId,
) -> Result<Response, ApiError> {
    let operation_url = format!(
        "{}/operations/{}",
        task_url(org, task, admin_route),
        receipt.command_id
    );
    let location = HeaderValue::from_str(&operation_url).map_err(|_| internal(request))?;
    let mut response = (
        StatusCode::ACCEPTED,
        Json(TaskAcceptanceResponse {
            operation_id: receipt.command_id,
            accepted_revision: receipt.event_revision.get(),
            operation_url,
        }),
    )
        .into_response();
    response.headers_mut().insert(header::LOCATION, location);
    Ok(response)
}

fn task_url(org: OrganizationId, task: TaskId, admin: bool) -> String {
    let authority = if admin { "/admin" } else { "" };
    format!("/api/v1{authority}/organizations/{org}/tasks/{task}")
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}", tag = "tasks", operation_id = "get_task_operation",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("operation_id" = String, Path)),
    responses((status = 200, body = TaskOperationResponse), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn operation(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    admin_route: Option<Extension<AdministrativeTaskRoutes>>,
    target: Result<Path<(OrganizationId, TaskId, DomainEventId)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Json<TaskOperationResponse>, ApiError> {
    let (org, task, operation) = path(target, request)?;
    let task_api = api(&state, request)?;
    let admin = administrator(
        &state,
        &browser,
        request,
        org,
        &headers,
        admin_route.is_some(),
    )
    .await?;
    let result = if let Some((admin, reason)) = admin {
        task_api
            .persistence
            .task_operation_as_admin(admin, reason, task, operation)
            .await
    } else {
        let grant = task_grant(&state, &browser, request, org, task).await?;
        task_api
            .persistence
            .task_operation(grant, task, operation)
            .await
    }
    .map_err(|error| workflow_error(error, request))?;
    let progress = result.progress.state();
    Ok(Json(TaskOperationResponse {
        id: result.id,
        kind: result.kind.as_str(),
        state: match progress {
            TaskOperationState::Accepted => TaskOperationStatusResponse::Accepted,
            TaskOperationState::Applied => TaskOperationStatusResponse::Applied,
            TaskOperationState::Failed => TaskOperationStatusResponse::Failed,
            TaskOperationState::Superseded => TaskOperationStatusResponse::Superseded,
        },
        accepted_revision: result.accepted_revision.get(),
        accepted_at: result.accepted_at,
        settled_at: result.settled_at,
        error_code: (progress == TaskOperationState::Failed).then_some("task_work_failed"),
        task_url: task_url(org, task, admin_route.is_some()),
    }))
}

async fn administrator(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request: CorrelationId,
    org: OrganizationId,
    headers: &HeaderMap,
    admin_route: bool,
) -> Result<Option<(PlatformAdminContext, AdministrativeReason)>, ApiError> {
    if !admin_route {
        return Ok(None);
    }
    let admin = admin_context(state, browser, request, PlatformScope::Organization(org)).await?;
    let reason = parse_reason(headers).map_err(|error| conditional_error(error, request))?;
    Ok(Some((admin, reason)))
}
