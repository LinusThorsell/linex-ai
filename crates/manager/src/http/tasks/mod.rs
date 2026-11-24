//! Authenticated task queries and task timeline.

pub mod commands;
pub mod cursor;
pub mod dto;
pub mod stream;

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{
        Path, Query, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};
use linex_application::{
    AuthorizationGrant, PlatformScope, ProjectCapability, authorize_project,
    workflow::{
        WorkflowFailure,
        queries::{
            PlatformTaskQueries, TaskPageQuery, TaskPageSize, TaskPosition, TaskQueries,
            TimelineQuery,
        },
    },
};
use linex_domain::{
    CorrelationId, ErrorCode, OrganizationId, ProjectId, Revision, TaskId, UtcTimestamp,
    workflow::{HistoryError, TaskLifecycle},
};
use serde::{Deserialize, Serialize};
use utoipa::IntoParams;

use crate::auth::AuthState;

use super::{
    browser_session::AuthenticatedBrowser,
    conditional::parse_reason,
    error::{ApiError, ApiErrorEnvelope},
    method_not_allowed,
    organizations::{
        admin_context, authenticated, conditional_error, member_context, tenancy_error,
    },
};

use cursor::TaskCursorKeys;
use dto::{
    DeveloperTaskResponse, DeveloperTaskTimelineResponse, TaskPageResponse, TaskResponse,
    TaskTimelineResponse,
};

#[derive(Clone)]
pub struct TaskApi {
    persistence: Arc<linex_persistence_postgres::PostgresPersistence>,
    queries: Arc<dyn TaskQueries>,
    platform_queries: Arc<dyn PlatformTaskQueries>,
    keys: Arc<TaskCursorKeys>,
    streams: stream::StreamControl,
    plane_refresh:
        Option<Arc<linex_application::workflow::plane_refresh::BrowserPlaneRefreshService>>,
}

impl TaskApi {
    pub fn configure_plane_refresh(
        &mut self,
        refresh: Arc<linex_application::workflow::plane_refresh::BrowserPlaneRefreshService>,
    ) {
        self.plane_refresh = Some(refresh);
    }

    pub fn close_streams_when(&mut self, stopped: tokio::sync::watch::Receiver<bool>) {
        self.streams.shutdown = Some(stopped);
    }

    #[must_use]
    pub fn new(
        persistence: Arc<linex_persistence_postgres::PostgresPersistence>,
        config: &crate::config::EncryptionConfig,
    ) -> Self {
        Self {
            persistence: persistence.clone(),
            queries: persistence.clone(),
            platform_queries: persistence,
            keys: Arc::new(TaskCursorKeys::from_config(config)),
            streams: stream::StreamControl::default(),
            plane_refresh: None,
        }
    }
}

pub(super) fn routes() -> Router<AuthState> {
    Router::new()
        .merge(stream::routes())
        .merge(commands::routes())
        .route(
            "/organizations/{organization_id}/tasks",
            get(list).fallback(method_not_allowed),
        )
        .route(
            "/organizations/{organization_id}/tasks/{task_id}",
            get(detail).fallback(method_not_allowed),
        )
        .route(
            "/organizations/{organization_id}/tasks/{task_id}/details",
            get(developer_detail).fallback(method_not_allowed),
        )
        .route(
            "/organizations/{organization_id}/tasks/{task_id}/events",
            get(timeline).fallback(method_not_allowed),
        )
        .route(
            "/organizations/{organization_id}/tasks/{task_id}/details/events",
            get(developer_timeline).fallback(method_not_allowed),
        )
        .route(
            "/admin/organizations/{organization_id}/tasks",
            get(admin_list).fallback(method_not_allowed),
        )
        .route(
            "/admin/organizations/{organization_id}/tasks/{task_id}",
            get(admin_detail).fallback(method_not_allowed),
        )
        .route(
            "/admin/organizations/{organization_id}/tasks/{task_id}/events",
            get(admin_timeline).fallback(method_not_allowed),
        )
}

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct TaskListParameters {
    pub project_id: Option<String>,
    pub lifecycle_state: Option<String>,
    pub author: Option<String>,
    pub search: Option<String>,
    pub limit: Option<u16>,
    pub cursor: Option<String>,
}

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct TimelineParameters {
    pub limit: Option<u16>,
    pub cursor: Option<String>,
}

#[derive(Serialize)]
struct ListBinding<'a> {
    kind: &'static str,
    audience: &'static str,
    org: OrganizationId,
    project: Option<ProjectId>,
    lifecycle: Option<&'static str>,
    author: Option<&'a str>,
    search: Option<&'a str>,
    sort: &'static str,
}

fn page_size(limit: Option<u16>, id: CorrelationId) -> Result<TaskPageSize, ApiError> {
    TaskPageSize::new(limit.unwrap_or(25)).ok_or_else(|| invalid(id))
}

fn invalid(id: CorrelationId) -> ApiError {
    ApiError::new(ErrorCode::InvalidRequest, id)
}

fn availability_error(id: CorrelationId) -> ApiError {
    ApiError::new(ErrorCode::ServiceUnavailable, id)
}

fn internal(id: CorrelationId) -> ApiError {
    ApiError::new(ErrorCode::InternalError, id)
}

fn api(state: &AuthState, id: CorrelationId) -> Result<&TaskApi, ApiError> {
    state.tasks.as_ref().ok_or_else(|| availability_error(id))
}

fn path<T>(value: Result<Path<T>, PathRejection>, id: CorrelationId) -> Result<T, ApiError> {
    value
        .map(|Path(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}

fn query<T>(value: Result<Query<T>, QueryRejection>, id: CorrelationId) -> Result<T, ApiError> {
    value.map(|Query(value)| value).map_err(|_| invalid(id))
}

fn normalize_filter(
    value: Option<String>,
    max: usize,
    id: CorrelationId,
) -> Result<Option<String>, ApiError> {
    value
        .map(|value| {
            let trimmed = value.trim();
            if value.len() > max || trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                return Err(invalid(id));
            }
            Ok(trimmed.to_owned())
        })
        .transpose()
}

fn list_query(
    parameters: TaskListParameters,
    id: CorrelationId,
) -> Result<TaskPageQuery, ApiError> {
    Ok(TaskPageQuery {
        project: parameters
            .project_id
            .map(|value| {
                value
                    .parse::<ProjectId>()
                    .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
            })
            .transpose()?,
        lifecycle: parameters
            .lifecycle_state
            .map(|value| TaskLifecycle::parse(&value).map_err(|_| invalid(id)))
            .transpose()?,
        author: normalize_filter(parameters.author, 256, id)?,
        search: normalize_filter(parameters.search, 120, id)?.map(|value| value.to_lowercase()),
        after: None,
        size: page_size(parameters.limit, id)?,
    })
}

fn list_binding<'a>(
    filters: &'a TaskPageQuery,
    org: OrganizationId,
    audience: &'static str,
) -> ListBinding<'a> {
    ListBinding {
        kind: "task-list",
        audience,
        org,
        project: filters.project,
        lifecycle: filters.lifecycle.map(TaskLifecycle::as_str),
        author: filters.author.as_deref(),
        search: filters.search.as_deref(),
        sort: "priority_age",
    }
}

fn decode_list(
    api: &TaskApi,
    org: OrganizationId,
    audience: &'static str,
    parameters: TaskListParameters,
    id: CorrelationId,
) -> Result<TaskPageQuery, ApiError> {
    let cursor = parameters.cursor.clone();
    let mut filters = list_query(parameters, id)?;
    if let Some(cursor) = cursor {
        let (priority_band, created_at, task_id): (i16, UtcTimestamp, TaskId) = api
            .keys
            .decode(&list_binding(&filters, org, audience), &cursor)
            .map_err(|()| invalid(id))?;
        if !(0..=3).contains(&priority_band) {
            return Err(invalid(id));
        }
        filters.after = Some(TaskPosition {
            priority_band,
            created_at,
            id: task_id,
        });
    }
    Ok(filters)
}

fn encode_list(
    api: &TaskApi,
    binding: &ListBinding<'_>,
    page: linex_application::workflow::queries::Page<
        linex_application::workflow::queries::ViewerTask,
    >,
    id: CorrelationId,
) -> Result<Json<TaskPageResponse>, ApiError> {
    let next_cursor = next(
        &page,
        |task| {
            let point = task.position();
            api.keys
                .encode(binding, (point.priority_band, point.created_at, point.id))
        },
        id,
    )?;
    Ok(Json(TaskPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

fn next<T>(
    page: &linex_application::workflow::queries::Page<T>,
    encode: impl FnOnce(&T) -> Result<String, ()>,
    id: CorrelationId,
) -> Result<Option<String>, ApiError> {
    if !page.has_more {
        return Ok(None);
    }
    let item = page.items.last().ok_or_else(|| internal(id))?;
    encode(item).map(Some).map_err(|()| internal(id))
}

fn timeline_query(
    api: &TaskApi,
    binding: &impl Serialize,
    parameters: TimelineParameters,
    id: CorrelationId,
) -> Result<TimelineQuery, ApiError> {
    Ok(TimelineQuery {
        after: parameters
            .cursor
            .map(|cursor| {
                let value = api
                    .keys
                    .decode(binding, &cursor)
                    .map_err(|()| invalid(id))?;
                Revision::new(value).map_err(|_| invalid(id))
            })
            .transpose()?,
        size: page_size(parameters.limit, id)?,
    })
}

fn etag(task: impl IntoResponse, revision: Revision) -> Response {
    let mut response = task.into_response();
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"rev-{}\"", revision.get())).expect("numeric revision"),
    );
    response
}

fn workflow_error(error: WorkflowFailure, id: CorrelationId) -> ApiError {
    let code = match error {
        WorkflowFailure::Access(failure) => return tenancy_error(failure, id),
        WorkflowFailure::History(HistoryError::InvalidInput) => ErrorCode::InvalidRequest,
        WorkflowFailure::History(HistoryError::Stale) => ErrorCode::RevisionConflict,
        WorkflowFailure::History(HistoryError::Inconsistent) => ErrorCode::InternalError,
        WorkflowFailure::PrerequisiteUnavailable => ErrorCode::ProjectNotReady,
        WorkflowFailure::PlaneRateLimited {
            reset_at,
            retry_after_seconds,
        } => {
            let until = reset_at.and_then(|reset| {
                let remaining = reset.as_offset_datetime() - time::OffsetDateTime::now_utc();
                remaining
                    .is_positive()
                    .then(|| u32::try_from(remaining.whole_seconds() + 1).unwrap_or(u32::MAX))
            });
            let seconds = [until, retry_after_seconds]
                .into_iter()
                .flatten()
                .max()
                .unwrap_or(60)
                .max(1);
            return ApiError::with_retry_after(ErrorCode::ProviderRateLimited, id, seconds);
        }
        WorkflowFailure::SessionInvalid => ErrorCode::AuthenticationRequired,
        _ => ErrorCode::InvalidTransition,
    };
    ApiError::new(code, id)
}

async fn task_grant<C: ProjectCapability>(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    id: CorrelationId,
    org: OrganizationId,
    task: TaskId,
) -> Result<AuthorizationGrant<C>, ApiError> {
    let member = member_context(state, browser, id, org).await?;
    let project = api(state, id)?
        .queries
        .resolve_task(member, task)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let repository = state
        .project_authorization
        .as_deref()
        .ok_or_else(|| availability_error(id))?;
    let grant = authorize_project::<C>(repository, authenticated(browser, id), project)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    if grant.scope().organization_id() != org {
        return Err(ApiError::new(ErrorCode::NotFound, id));
    }
    Ok(grant)
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks", tag = "tasks", operation_id = "list_tasks",
    params(("organization_id" = String, Path), TaskListParameters),
    responses((status = 200, body = TaskPageResponse), (status = 400, body = ApiErrorEnvelope),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn list(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization: Result<Path<OrganizationId>, PathRejection>,
    parameters: Result<Query<TaskListParameters>, QueryRejection>,
) -> Result<Json<TaskPageResponse>, ApiError> {
    let org = path(organization, id)?;
    let member = member_context(&state, &browser, id, org).await?;
    let api = api(&state, id)?;
    let filters = decode_list(api, org, "operational", query(parameters, id)?, id)?;
    let page = api
        .queries
        .list_tasks(member, filters.clone())
        .await
        .map_err(|error| workflow_error(error, id))?;
    encode_list(api, &list_binding(&filters, org, "operational"), page, id)
}

#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/tasks", tag = "tasks", operation_id = "list_admin_tasks",
    params(("organization_id" = String, Path), ("X-Linex-Admin-Reason" = String, Header), TaskListParameters),
    responses((status = 200, body = TaskPageResponse), (status = 400, body = ApiErrorEnvelope),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn admin_list(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization: Result<Path<OrganizationId>, PathRejection>,
    parameters: Result<Query<TaskListParameters>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Json<TaskPageResponse>, ApiError> {
    let org = path(organization, id)?;
    let admin = admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, id))?;
    let api = api(&state, id)?;
    let filters = decode_list(api, org, "administrator", query(parameters, id)?, id)?;
    let page = api
        .platform_queries
        .list_tasks_as_admin(admin, reason, filters.clone())
        .await
        .map_err(|error| workflow_error(error, id))?;
    encode_list(api, &list_binding(&filters, org, "administrator"), page, id)
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}", tag = "tasks", operation_id = "get_task",
    params(("organization_id" = String, Path), ("task_id" = String, Path)),
    responses((status = 200, body = TaskResponse, headers(("ETag" = String))),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn detail(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, id)?;
    let grant = task_grant(&state, &browser, id, org, task).await?;
    let detail = api(&state, id)?
        .queries
        .viewer_task(grant, task)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let revision = detail.task.status.revision;
    Ok(etag(Json(TaskResponse::from(detail.task)), revision))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/details", tag = "tasks", operation_id = "get_developer_task",
    params(("organization_id" = String, Path), ("task_id" = String, Path)),
    responses((status = 200, body = DeveloperTaskResponse, headers(("ETag" = String))),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn developer_detail(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, id)?;
    let grant = task_grant(&state, &browser, id, org, task).await?;
    let detail = api(&state, id)?
        .queries
        .developer_task(grant, task)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let revision = detail.task.operational.status.revision;
    Ok(etag(
        Json(DeveloperTaskResponse::from(detail.task)),
        revision,
    ))
}

#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}", tag = "tasks", operation_id = "get_admin_task",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("X-Linex-Admin-Reason" = String, Header)),
    responses((status = 200, body = DeveloperTaskResponse, headers(("ETag" = String))),
        (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn admin_detail(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, id)?;
    let admin = admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, id))?;
    let detail = api(&state, id)?
        .platform_queries
        .task_as_admin(admin, reason, task)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let revision = detail.task.operational.status.revision;
    Ok(etag(
        Json(DeveloperTaskResponse::from(detail.task)),
        revision,
    ))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/events", tag = "tasks", operation_id = "list_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), TimelineParameters),
    responses((status = 200, body = TaskTimelineResponse), (status = 400, body = ApiErrorEnvelope),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn timeline(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    parameters: Result<Query<TimelineParameters>, QueryRejection>,
) -> Result<Json<TaskTimelineResponse>, ApiError> {
    let (org, task) = path(target, id)?;
    let api = api(&state, id)?;
    let binding = ("timeline", org, task, "operational", "revision_asc");
    let timeline = timeline_query(api, &binding, query(parameters, id)?, id)?;
    let grant = task_grant(&state, &browser, id, org, task).await?;
    let page = api
        .queries
        .viewer_timeline(grant, task, timeline)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let next_cursor = next(
        &page,
        |event| api.keys.encode(&binding, event.revision.get()),
        id,
    )?;
    Ok(Json(TaskTimelineResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/details/events", tag = "tasks", operation_id = "list_developer_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), TimelineParameters),
    responses((status = 200, body = DeveloperTaskTimelineResponse), (status = 400, body = ApiErrorEnvelope),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn developer_timeline(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    parameters: Result<Query<TimelineParameters>, QueryRejection>,
) -> Result<Json<DeveloperTaskTimelineResponse>, ApiError> {
    let (org, task) = path(target, id)?;
    let api = api(&state, id)?;
    let binding = ("timeline", org, task, "developer", "revision_asc");
    let timeline = timeline_query(api, &binding, query(parameters, id)?, id)?;
    let grant = task_grant(&state, &browser, id, org, task).await?;
    let page = api
        .queries
        .developer_timeline(grant, task, timeline)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let next_cursor = next(
        &page,
        |event| api.keys.encode(&binding, event.operational.revision.get()),
        id,
    )?;
    Ok(Json(DeveloperTaskTimelineResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/events", tag = "tasks", operation_id = "list_admin_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("X-Linex-Admin-Reason" = String, Header), TimelineParameters),
    responses((status = 200, body = DeveloperTaskTimelineResponse), (status = 400, body = ApiErrorEnvelope),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn admin_timeline(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    parameters: Result<Query<TimelineParameters>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Json<DeveloperTaskTimelineResponse>, ApiError> {
    let (org, task) = path(target, id)?;
    let admin = admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, id))?;
    let api = api(&state, id)?;
    let binding = ("timeline", org, task, "administrator", "revision_asc");
    let timeline = timeline_query(api, &binding, query(parameters, id)?, id)?;
    let page = api
        .platform_queries
        .timeline_as_admin(admin, reason, task, timeline)
        .await
        .map_err(|error| workflow_error(error, id))?;
    let next_cursor = next(
        &page,
        |event| api.keys.encode(&binding, event.operational.revision.get()),
        id,
    )?;
    Ok(Json(DeveloperTaskTimelineResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}
