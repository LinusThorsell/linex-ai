//! Safe project management DTOs; ordinary and scoped administrative ports differ.
pub(crate) mod choices;
use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{idempotency, parse_if_match, parse_reason},
    error::{ApiError, ApiErrorEnvelope},
    organizations::{
        admin_context, authenticated, conditional_error, member_context, owner_context,
        tenancy_error,
    },
    plane_connections::AccessPath,
};
use crate::auth::AuthState;
use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthorizationGrant, ConfigureProjectSettings, PlatformScope, authorize_project,
    projects::{
        CreateProjectCommand, EditProjectCommand, PlatformProjectRepository, ProjectConfiguration,
        ProjectFailure, ProjectMappings, ProjectPagePosition, ProjectRepository, ProjectSummary,
        RecoverableProject, TransitionProjectCommand,
    },
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, ErrorCode, OrganizationId, ProjectId, ProjectName,
    ProjectPolicyError, ProjectTransition, ProviderConnectionId, UserId, UtcTimestamp,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectLifecycleDto {
    Draft,
    Enabled,
    Disabled,
    Deleting,
}
impl From<linex_domain::ProjectLifecycle> for ProjectLifecycleDto {
    fn from(state: linex_domain::ProjectLifecycle) -> Self {
        match state {
            linex_domain::ProjectLifecycle::Draft => Self::Draft,
            linex_domain::ProjectLifecycle::Enabled => Self::Enabled,
            linex_domain::ProjectLifecycle::Disabled => Self::Disabled,
            linex_domain::ProjectLifecycle::Deleting => Self::Deleting,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct ProjectSummaryResponse {
    #[schema(value_type=String,format="uuid")]
    pub id: ProjectId,
    pub display_name: String,
    pub state: ProjectLifecycleDto,
    pub revision: i64,
    #[schema(value_type=String,format="date-time")]
    pub created_at: UtcTimestamp,
    #[schema(value_type=String,format="date-time")]
    pub updated_at: UtcTimestamp,
}
impl From<ProjectSummary> for ProjectSummaryResponse {
    fn from(p: ProjectSummary) -> Self {
        Self {
            id: p.id,
            display_name: p.name.as_str().into(),
            state: p.lifecycle.into(),
            revision: p.revision.get(),
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectMappingsDto {
    #[schema(value_type=String,format="uuid")]
    pub plane_connection_id: ProviderConnectionId,
    #[schema(value_type=String,format="uuid")]
    pub plane_discovery_id: ConnectionOperationId,
    pub plane_workspace: String,
    pub plane_project_id: String,
    #[schema(value_type=String,format="uuid")]
    pub github_connection_id: ProviderConnectionId,
    /// Exact decimal numeric identity, never a JavaScript floating-point number.
    pub github_repository_id: String,
}
impl From<ProjectMappings> for ProjectMappingsDto {
    fn from(m: ProjectMappings) -> Self {
        Self {
            plane_connection_id: m.plane_connection_id,
            plane_discovery_id: m.plane_discovery_id,
            plane_workspace: m.plane_workspace,
            plane_project_id: m.plane_project_id,
            github_connection_id: m.github_connection_id,
            github_repository_id: m.github_repository_id.to_string(),
        }
    }
}
impl TryFrom<ProjectMappingsDto> for ProjectMappings {
    type Error = ();
    fn try_from(m: ProjectMappingsDto) -> Result<Self, ()> {
        let repository = m.github_repository_id.parse::<i64>().map_err(|_| ())?;
        if repository <= 0 || repository.to_string() != m.github_repository_id {
            return Err(());
        }
        let result = Self {
            plane_connection_id: m.plane_connection_id,
            plane_discovery_id: m.plane_discovery_id,
            plane_workspace: m.plane_workspace,
            plane_project_id: m.plane_project_id,
            github_connection_id: m.github_connection_id,
            github_repository_id: repository,
        };
        result.validate().map_err(|_| ())?;
        Ok(result)
    }
}
#[derive(Serialize, ToSchema)]
pub struct ProjectConfigurationResponse {
    pub project: ProjectSummaryResponse,
    pub mappings: Option<ProjectMappingsDto>,
    pub readiness_blockers: Vec<String>,
}
impl From<ProjectConfiguration> for ProjectConfigurationResponse {
    fn from(p: ProjectConfiguration) -> Self {
        Self {
            project: p.project.into(),
            mappings: p.mappings.map(Into::into),
            readiness_blockers: p
                .blockers
                .into_iter()
                .map(|browser| browser.as_str().into())
                .collect(),
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct RecoverableProjectResponse {
    #[schema(value_type=String,format="uuid")]
    pub id: ProjectId,
    pub display_name: String,
    pub revision: i64,
    #[schema(value_type=String,format="date-time")]
    pub deleted_at: UtcTimestamp,
    #[schema(value_type=String,format="date-time")]
    pub recovery_deadline: UtcTimestamp,
}
impl From<RecoverableProject> for RecoverableProjectResponse {
    fn from(p: RecoverableProject) -> Self {
        Self {
            id: p.id,
            display_name: p.name.as_str().into(),
            revision: p.revision.get(),
            deleted_at: p.deleted_at,
            recovery_deadline: p.recovery_deadline,
        }
    }
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProjectRequest {
    #[schema(min_length = 1, max_length = 120)]
    pub display_name: String,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditProjectRequest {
    #[schema(min_length = 1, max_length = 120)]
    pub display_name: String,
    /// Required: send saved mappings to retain them, or explicit null to clear them.
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required = true)]
    pub mappings: Option<ProjectMappingsDto>,
}
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStateChange {
    Enable,
    Disable,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeProjectStateRequest {
    pub action: ProjectStateChange,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteProjectRequest {
    pub typed_name: String,
}
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct ProjectPageQuery {
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u16>,
    #[param(max_length = 512)]
    pub cursor: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct ProjectPageResponse {
    pub items: Vec<ProjectSummaryResponse>,
    pub next_cursor: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    v: u8,
    org: OrganizationId,
    actor: UserId,
    administrative: bool,
    after: ProjectId,
}

pub(super) fn error(f: ProjectFailure, request_id: CorrelationId) -> ApiError {
    match f {
        ProjectFailure::Tenancy(e) => tenancy_error(e, request_id),
        ProjectFailure::Policy(p) => ApiError::new(
            match p {
                ProjectPolicyError::InvalidName | ProjectPolicyError::ConfirmationMismatch => {
                    ErrorCode::ValidationFailed
                }
                ProjectPolicyError::RevisionConflict => ErrorCode::RevisionConflict,
                ProjectPolicyError::NotReady => ErrorCode::ProjectNotReady,
                ProjectPolicyError::NonterminalTasks
                | ProjectPolicyError::InvalidTransition
                | ProjectPolicyError::RecoveryExpired => ErrorCode::InvalidTransition,
            },
            request_id,
        ),
        ProjectFailure::PlaneTupleInUse => ApiError::new(ErrorCode::InvalidTransition, request_id),
    }
}
fn repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn ProjectRepository>, ApiError> {
    state
        .projects
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}
fn platform_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn PlatformProjectRepository>, ApiError> {
    state
        .platform_projects
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}
fn org(
    path: Result<Path<String>, PathRejection>,
    request_id: CorrelationId,
) -> Result<OrganizationId, ApiError> {
    path.map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?
        .0
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}
pub(super) fn scope(
    path: Result<Path<(String, String)>, PathRejection>,
    request_id: CorrelationId,
) -> Result<(OrganizationId, ProjectId), ApiError> {
    let Path((o, p)) = path.map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?;
    Ok((
        o.parse()
            .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?,
        p.parse()
            .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?,
    ))
}
pub(super) fn versioned(value: impl Serialize, revision: i64, status: StatusCode) -> Response {
    let mut response = (status, Json(value)).into_response();
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"rev-{revision}\"")).expect("numeric ETag"),
    );
    response
}
pub(super) async fn grant(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    org: OrganizationId,
    id: ProjectId,
) -> Result<AuthorizationGrant<ConfigureProjectSettings>, ApiError> {
    let repo = state
        .project_authorization
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))?;
    let readable = authorize_project::<linex_application::ViewProjectOperationalStatus>(
        repo.as_ref(),
        authenticated(browser, request_id),
        id,
    )
    .await
    .map_err(|failure| tenancy_error(failure, request_id))?;
    if readable.scope().organization_id() != org {
        return Err(ApiError::new(ErrorCode::NotFound, request_id));
    }
    let grant = authorize_project::<ConfigureProjectSettings>(
        repo.as_ref(),
        authenticated(browser, request_id),
        id,
    )
    .await
    .map_err(|e| tenancy_error(e, request_id))?;
    if grant.scope().organization_id() != org {
        return Err(ApiError::new(ErrorCode::NotFound, request_id));
    }
    Ok(grant)
}

#[utoipa::path(operation_id="list_projects",get,path="/api/v1/organizations/{organization_id}/projects",tag="projects",params(("organization_id"=String,Path),ProjectPageQuery),responses((status=200,body=ProjectPageResponse),(status=400,body=ApiErrorEnvelope)))]
pub(crate) async fn list(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    query: Result<Query<ProjectPageQuery>, QueryRejection>,
) -> Result<Json<ProjectPageResponse>, ApiError> {
    let org = org(path, request_id)?;
    let Query(q) = query.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let limit = q.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    let administrative = matches!(mode, AccessPath::Administrator);
    let actor = authenticated(&browser, request_id).user_id();
    let after = q
        .cursor
        .map(|c| {
            if c.len() > 512 {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            let bytes = URL_SAFE_NO_PAD
                .decode(&c)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            if URL_SAFE_NO_PAD.encode(&bytes) != c {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            let c: Cursor = serde_json::from_slice(&bytes)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            if c.v != 1 || c.org != org || c.actor != actor || c.administrative != administrative {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            Ok(ProjectPagePosition(c.after))
        })
        .transpose()?;
    let page = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .list(
                    member_context(&state, &browser, request_id, org).await?,
                    after,
                    limit,
                )
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .list_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    after,
                    limit,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|p| {
                serde_json::to_vec(&Cursor {
                    v: 1,
                    org,
                    actor,
                    administrative,
                    after: p.id,
                })
                .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
            })
            .transpose()
            .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?
    } else {
        None
    };
    Ok(Json(ProjectPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}
#[utoipa::path(operation_id="create_project",post,path="/api/v1/organizations/{organization_id}/projects",tag="projects",params(("organization_id"=String,Path)),request_body=CreateProjectRequest,responses((status=201,body=ProjectSummaryResponse),(status=409,body=ApiErrorEnvelope)))]
pub(crate) async fn create(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<CreateProjectRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = org(path, request_id)?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let name = ProjectName::new(&body.display_name)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let reason = if matches!(mode, AccessPath::Administrator) {
        Some(parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?)
    } else {
        None
    };
    let canonical = serde_json::to_vec(&(
        org,
        authenticated(&browser, request_id).user_id(),
        name.as_str(),
        reason
            .as_ref()
            .map(linex_domain::AdministrativeReason::as_str),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?;
    let command = CreateProjectCommand {
        name,
        idempotency: idempotency(&headers, b"project.create", &canonical)
            .map_err(|e| conditional_error(e, request_id))?,
    };
    let created = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .create(
                    owner_context(&state, &browser, request_id, org).await?,
                    command,
                )
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .create_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    reason.expect("admin reason"),
                    command,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = created.project.revision.get();
    let location = format!(
        "/api/v1/{}organizations/{org}/projects/{}",
        if matches!(mode, AccessPath::Administrator) {
            "admin/"
        } else {
            ""
        },
        created.project.id
    );
    let mut response = versioned(
        ProjectSummaryResponse::from(created.project),
        revision,
        StatusCode::CREATED,
    );
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&location).expect("canonical identifiers"),
    );
    response.headers_mut().insert(
        "idempotency-replayed",
        HeaderValue::from_static(if created.replayed { "true" } else { "false" }),
    );
    Ok(response)
}
#[utoipa::path(operation_id="read_project_configuration",get,path="/api/v1/organizations/{organization_id}/projects/{project_id}",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),responses((status=200,body=ProjectConfigurationResponse)))]
pub(crate) async fn read(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .configuration(grant(&state, &browser, request_id, org, id).await?)
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .configuration_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.project.revision.get();
    Ok(versioned(
        ProjectConfigurationResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}
#[utoipa::path(operation_id="edit_project_configuration",patch,path="/api/v1/organizations/{organization_id}/projects/{project_id}",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),request_body=EditProjectRequest,responses((status=200,body=ProjectConfigurationResponse)))]
pub(crate) async fn edit(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<EditProjectRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let command = EditProjectCommand {
        expected,
        name: ProjectName::new(&body.display_name)
            .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?,
        mappings: body
            .mappings
            .map(TryInto::try_into)
            .transpose()
            .map_err(|()| ApiError::new(ErrorCode::ValidationFailed, request_id))?,
    };
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .edit(grant(&state, &browser, request_id, org, id).await?, command)
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .edit_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                    command,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.project.revision.get();
    Ok(versioned(
        ProjectConfigurationResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}
#[utoipa::path(operation_id="change_project_state",post,path="/api/v1/organizations/{organization_id}/projects/{project_id}/state",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),request_body=ChangeProjectStateRequest,responses((status=200,body=ProjectSummaryResponse),(status=409,body=ApiErrorEnvelope)))]
pub(crate) async fn change_state(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<ChangeProjectStateRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let command = TransitionProjectCommand {
        expected,
        transition: match body.action {
            ProjectStateChange::Enable => ProjectTransition::Enable,
            ProjectStateChange::Disable => ProjectTransition::Disable,
        },
        typed_name: None,
    };
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .transition(grant(&state, &browser, request_id, org, id).await?, command)
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .transition_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                    command,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.revision.get();
    Ok(versioned(
        ProjectSummaryResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}
#[utoipa::path(operation_id="delete_project",delete,path="/api/v1/organizations/{organization_id}/projects/{project_id}",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),request_body=DeleteProjectRequest,responses((status=200,body=RecoverableProjectResponse)))]
pub(crate) async fn delete(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<DeleteProjectRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let command = TransitionProjectCommand {
        expected,
        transition: ProjectTransition::Delete,
        typed_name: Some(body.typed_name),
    };
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .delete(
                    owner_context(&state, &browser, request_id, org).await?,
                    id,
                    command,
                )
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .delete_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                    command,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.revision.get();
    Ok(versioned(
        RecoverableProjectResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}
#[utoipa::path(operation_id="read_project_recovery",get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/recovery",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),responses((status=200,body=RecoverableProjectResponse)))]
pub(crate) async fn recovery(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .recovery(owner_context(&state, &browser, request_id, org).await?, id)
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .recovery_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.revision.get();
    Ok(versioned(
        RecoverableProjectResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}
#[utoipa::path(operation_id="restore_project",post,path="/api/v1/organizations/{organization_id}/projects/{project_id}/restore",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path)),responses((status=200,body=ProjectSummaryResponse)))]
pub(crate) async fn restore(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, id) = scope(path, request_id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .restore(
                    owner_context(&state, &browser, request_id, org).await?,
                    id,
                    expected,
                )
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .restore_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    id,
                    expected,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let revision = value.revision.get();
    Ok(versioned(
        ProjectSummaryResponse::from(value),
        revision,
        StatusCode::OK,
    ))
}

#[cfg(test)]
mod tests {
    use super::EditProjectRequest;
    use serde_json::json;

    #[test]
    fn project_edit_requires_explicit_mapping_intent() {
        assert!(
            serde_json::from_value::<EditProjectRequest>(json!({
                "display_name": "Rename only"
            }))
            .is_err()
        );
        let clear: EditProjectRequest = serde_json::from_value(json!({
            "display_name": "Explicit clear", "mappings": null
        }))
        .unwrap();
        assert!(clear.mappings.is_none());
    }
}
