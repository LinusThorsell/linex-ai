//! M2.4 project-role administration HTTP contract.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use linex_application::{
    AddProjectRoleCommand, AuthorizationScope, ListProjectRoleAssignments,
    ManageProjectRoleAssignments, Page, PlatformProjectAuthorizationRepository,
    PlatformProjectRoleRepository, PlatformScope, ProjectAuthorizationRepository,
    ProjectRoleAssignmentRecord, ProjectRolePagePosition, ProjectRoleRepository, authorize_project,
    authorize_project_as_admin,
};
use linex_domain::{
    AdministrativeReason, CorrelationId, ErrorCode, MembershipId, OrganizationId, ProjectId,
    ProjectRole, ProjectRoleAssignmentId,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::AuthState;

use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{
        ConditionalError, decode_project_role_cursor, encode_project_role_cursor, idempotency,
        parse_if_match, parse_reason,
    },
    error::{ApiError, ApiErrorEnvelope},
    organizations::{admin_context, authenticated, conditional_error, tenancy_error},
};

const DEFAULT_PAGE_SIZE: u16 = 25;
const MAX_PAGE_SIZE: u16 = 100;
const OWNER_AUDIENCE: &str = "organization_owner";
const ADMIN_AUDIENCE: &str = "platform_administrator";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectRoleDto {
    Operator,
    Developer,
    Viewer,
}

impl From<ProjectRoleDto> for ProjectRole {
    fn from(value: ProjectRoleDto) -> Self {
        match value {
            ProjectRoleDto::Operator => Self::Operator,
            ProjectRoleDto::Developer => Self::Developer,
            ProjectRoleDto::Viewer => Self::Viewer,
        }
    }
}

impl From<ProjectRole> for ProjectRoleDto {
    fn from(value: ProjectRole) -> Self {
        match value {
            ProjectRole::Operator => Self::Operator,
            ProjectRole::Developer => Self::Developer,
            ProjectRole::Viewer => Self::Viewer,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ProjectRolePageQuery {
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u16>,
    #[param(max_length = 512)]
    pub cursor: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddProjectRoleRequest {
    #[schema(value_type = String, format = "uuid")]
    pub organization_membership_id: MembershipId,
    pub role: ProjectRoleDto,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeProjectRoleRequest {
    pub role: ProjectRoleDto,
}

#[derive(Serialize, ToSchema)]
pub struct ProjectRoleAssignmentResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: ProjectRoleAssignmentId,
    #[schema(value_type = String, format = "uuid")]
    pub project_id: ProjectId,
    #[schema(value_type = String, format = "uuid")]
    pub organization_membership_id: MembershipId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub role: ProjectRoleDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    #[schema(value_type = String, format = "date-time")]
    pub updated_at: linex_domain::UtcTimestamp,
}

impl From<ProjectRoleAssignmentRecord> for ProjectRoleAssignmentResponse {
    fn from(value: ProjectRoleAssignmentRecord) -> Self {
        Self {
            id: value.id,
            project_id: value.project_id,
            organization_membership_id: value.organization_membership_id,
            github_login: value.github_login,
            display_name: value.display_name,
            role: value.role.into(),
            revision: value.revision.get(),
            created_at: value.created_at,
            updated_at: value.updated_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProjectRoleAssignmentPageResponse {
    pub items: Vec<ProjectRoleAssignmentResponse>,
    pub next_cursor: Option<String>,
}

fn authorization_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn ProjectAuthorizationRepository>, ApiError> {
    state
        .project_authorization
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn platform_authorization_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn PlatformProjectAuthorizationRepository>, ApiError> {
    state
        .platform_project_authorization
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn role_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn ProjectRoleRepository>, ApiError> {
    state
        .project_roles
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn platform_role_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn PlatformProjectRoleRepository>, ApiError> {
    state
        .platform_project_roles
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn path_payload<T>(
    payload: Result<Path<T>, PathRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Path(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn query_payload<T>(
    payload: Result<Query<T>, QueryRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Query(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))
}

fn json_payload<T>(
    payload: Result<Json<T>, JsonRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))
}

fn parse_id<T: core::str::FromStr>(value: &str, request_id: CorrelationId) -> Result<T, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn page_size(query: &ProjectRolePageQuery, request_id: CorrelationId) -> Result<u16, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    Ok(limit)
}

fn project_scope(
    scope: AuthorizationScope,
    request_id: CorrelationId,
) -> Result<(OrganizationId, ProjectId), ApiError> {
    match scope {
        AuthorizationScope::Project {
            organization_id,
            project_id,
        } => Ok((organization_id, project_id)),
        AuthorizationScope::Organization(_) => {
            Err(ApiError::new(ErrorCode::InternalError, request_id))
        }
    }
}

fn with_etag(status: StatusCode, body: impl Serialize, revision: i64) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"rev-{revision}\""))
            .expect("a positive numeric revision is an HTTP entity tag"),
    );
    response
}

fn page_response(
    page: Page<ProjectRoleAssignmentRecord>,
    audience: &str,
    organization_id: OrganizationId,
    project_id: ProjectId,
) -> Result<ProjectRoleAssignmentPageResponse, ConditionalError> {
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|item| {
                encode_project_role_cursor(
                    audience,
                    organization_id,
                    project_id,
                    ProjectRolePagePosition {
                        created_at: item.created_at,
                        id: item.id,
                    },
                )
            })
            .transpose()?
    } else {
        None
    };
    Ok(ProjectRoleAssignmentPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    })
}

fn creation_idempotency(
    headers: &HeaderMap,
    audience: &str,
    organization_id: Option<OrganizationId>,
    project_id: ProjectId,
    membership_id: MembershipId,
    role: ProjectRole,
    reason: Option<&AdministrativeReason>,
) -> Result<linex_application::IdempotencyInput, ConditionalError> {
    let canonical = format!(
        "{audience}\n{}\n{project_id}\n{membership_id}\n{}\n{}",
        organization_id.map_or_else(String::new, |id| id.to_string()),
        role.as_str(),
        reason.map_or("", AdministrativeReason::as_str)
    );
    idempotency(headers, b"project_role.add", canonical.as_bytes())
}

/// List explicit role assignments as the current Organization Owner.
#[utoipa::path(get, path = "/api/v1/projects/{project_id}/roles", tag = "project-roles", params(("project_id" = String, Path), ProjectRolePageQuery), responses((status = 200, body = ProjectRoleAssignmentPageResponse), (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn list_project_roles(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    project_id: Result<Path<String>, PathRejection>,
    query: Result<Query<ProjectRolePageQuery>, QueryRejection>,
) -> Result<Json<ProjectRoleAssignmentPageResponse>, ApiError> {
    let project_id = parse_id(&path_payload(project_id, request_id)?, request_id)?;
    let query = query_payload(query, request_id)?;
    let limit = page_size(&query, request_id)?;
    let repository = authorization_repository(&state, request_id)?;
    let grant = authorize_project::<ListProjectRoleAssignments>(
        repository.as_ref(),
        authenticated(&browser, request_id),
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    let (organization_id, project_id) = project_scope(grant.scope(), request_id)?;
    let after = decode_project_role_cursor(
        query.cursor.as_deref(),
        OWNER_AUDIENCE,
        organization_id,
        project_id,
    )
    .map_err(|error| conditional_error(error, request_id))?;
    let page = role_repository(&state, request_id)?
        .list_project_roles(grant, after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(Json(
        page_response(page, OWNER_AUDIENCE, organization_id, project_id)
            .map_err(|error| conditional_error(error, request_id))?,
    ))
}

/// Add one role assignment as the current Organization Owner.
#[utoipa::path(post, path = "/api/v1/projects/{project_id}/roles", tag = "project-roles", params(("project_id" = String, Path)), request_body = AddProjectRoleRequest, responses((status = 201, body = ProjectRoleAssignmentResponse), (status = 409, body = ApiErrorEnvelope), (status = 422, body = ApiErrorEnvelope)))]
pub(crate) async fn add_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    project_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<AddProjectRoleRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project_id = parse_id(&path_payload(project_id, request_id)?, request_id)?;
    let payload = json_payload(payload, request_id)?;
    let role = payload.role.into();
    let idempotency = creation_idempotency(
        &headers,
        OWNER_AUDIENCE,
        None,
        project_id,
        payload.organization_membership_id,
        role,
        None,
    )
    .map_err(|error| conditional_error(error, request_id))?;
    let repository = authorization_repository(&state, request_id)?;
    let grant = authorize_project::<ManageProjectRoleAssignments>(
        repository.as_ref(),
        authenticated(&browser, request_id),
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    let result = role_repository(&state, request_id)?
        .add_project_role(
            grant,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: payload.organization_membership_id,
                role,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let assignment = result.assignment;
    let mut response = with_etag(
        StatusCode::CREATED,
        ProjectRoleAssignmentResponse::from(assignment.clone()),
        assignment.revision.get(),
    );
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&format!(
            "/api/v1/projects/{}/roles/{}",
            assignment.project_id, assignment.id
        ))
        .expect("UUID paths are header-safe"),
    );
    Ok(response)
}

/// Change one role assignment using a strong revision precondition.
#[utoipa::path(patch, path = "/api/v1/projects/{project_id}/roles/{assignment_id}", tag = "project-roles", params(("project_id" = String, Path), ("assignment_id" = String, Path)), request_body = ChangeProjectRoleRequest, responses((status = 200, body = ProjectRoleAssignmentResponse), (status = 412, body = ApiErrorEnvelope), (status = 428, body = ApiErrorEnvelope)))]
pub(crate) async fn change_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<ChangeProjectRoleRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project_id, assignment_id) = path_payload(path, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let assignment_id = parse_id(&assignment_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let role = json_payload(payload, request_id)?.role.into();
    let repository = authorization_repository(&state, request_id)?;
    let grant = authorize_project::<ManageProjectRoleAssignments>(
        repository.as_ref(),
        authenticated(&browser, request_id),
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    let assignment = role_repository(&state, request_id)?
        .change_project_role(grant, assignment_id, expected, role)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(with_etag(
        StatusCode::OK,
        ProjectRoleAssignmentResponse::from(assignment.clone()),
        assignment.revision.get(),
    ))
}

/// Remove one role assignment using a strong revision precondition.
#[utoipa::path(delete, path = "/api/v1/projects/{project_id}/roles/{assignment_id}", tag = "project-roles", params(("project_id" = String, Path), ("assignment_id" = String, Path)), responses((status = 204), (status = 412, body = ApiErrorEnvelope), (status = 428, body = ApiErrorEnvelope)))]
pub(crate) async fn remove_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (project_id, assignment_id) = path_payload(path, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let assignment_id = parse_id(&assignment_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let repository = authorization_repository(&state, request_id)?;
    let grant = authorize_project::<ManageProjectRoleAssignments>(
        repository.as_ref(),
        authenticated(&browser, request_id),
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    role_repository(&state, request_id)?
        .remove_project_role(grant, assignment_id, expected)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_grant<C: linex_application::ProjectCapability>(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    organization_id: OrganizationId,
    project_id: ProjectId,
) -> Result<linex_application::AuthorizationGrant<C>, ApiError> {
    let admin = admin_context(
        state,
        browser,
        request_id,
        PlatformScope::Organization(organization_id),
    )
    .await?;
    let repository = platform_authorization_repository(state, request_id)?;
    authorize_project_as_admin::<C>(repository.as_ref(), admin, project_id)
        .await
        .map_err(|error| tenancy_error(error, request_id))
}

/// List explicit assignments through a reason-bearing scoped admin route.
#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles", tag = "platform-administration", params(("organization_id" = String, Path), ("project_id" = String, Path), ProjectRolePageQuery), responses((status = 200, body = ProjectRoleAssignmentPageResponse), (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn list_admin_project_roles(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    query: Result<Query<ProjectRolePageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Json<ProjectRoleAssignmentPageResponse>, ApiError> {
    let (organization_id, project_id) = path_payload(path, request_id)?;
    let organization_id = parse_id(&organization_id, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let query = query_payload(query, request_id)?;
    let limit = page_size(&query, request_id)?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(
        &state,
        &browser,
        request_id,
        PlatformScope::Organization(organization_id),
    )
    .await?;
    let after = decode_project_role_cursor(
        query.cursor.as_deref(),
        ADMIN_AUDIENCE,
        organization_id,
        project_id,
    )
    .map_err(|error| conditional_error(error, request_id))?;
    let repository = platform_authorization_repository(&state, request_id)?;
    let grant = authorize_project_as_admin::<ListProjectRoleAssignments>(
        repository.as_ref(),
        admin,
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    let page = platform_role_repository(&state, request_id)?
        .list_project_roles_as_admin(grant, &reason, after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(Json(
        page_response(page, ADMIN_AUDIENCE, organization_id, project_id)
            .map_err(|error| conditional_error(error, request_id))?,
    ))
}

/// Add one role assignment through a reason-bearing scoped admin route.
#[utoipa::path(post, path = "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles", tag = "platform-administration", params(("organization_id" = String, Path), ("project_id" = String, Path)), request_body = AddProjectRoleRequest, responses((status = 201, body = ProjectRoleAssignmentResponse), (status = 409, body = ApiErrorEnvelope), (status = 422, body = ApiErrorEnvelope)))]
pub(crate) async fn add_admin_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<AddProjectRoleRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (organization_id, project_id) = path_payload(path, request_id)?;
    let organization_id = parse_id(&organization_id, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let payload = json_payload(payload, request_id)?;
    let role = payload.role.into();
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let idempotency = creation_idempotency(
        &headers,
        ADMIN_AUDIENCE,
        Some(organization_id),
        project_id,
        payload.organization_membership_id,
        role,
        Some(&reason),
    )
    .map_err(|error| conditional_error(error, request_id))?;
    let grant = admin_grant::<ManageProjectRoleAssignments>(
        &state,
        &browser,
        request_id,
        organization_id,
        project_id,
    )
    .await?;
    let result = platform_role_repository(&state, request_id)?
        .add_project_role_as_admin(
            grant,
            &reason,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: payload.organization_membership_id,
                role,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let assignment = result.assignment;
    let mut response = with_etag(
        StatusCode::CREATED,
        ProjectRoleAssignmentResponse::from(assignment.clone()),
        assignment.revision.get(),
    );
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&format!(
            "/api/v1/admin/organizations/{organization_id}/projects/{}/roles/{}",
            assignment.project_id, assignment.id
        ))
        .expect("UUID paths are header-safe"),
    );
    Ok(response)
}

/// Change one assignment through a reason-bearing scoped admin route.
#[utoipa::path(patch, path = "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}", tag = "platform-administration", params(("organization_id" = String, Path), ("project_id" = String, Path), ("assignment_id" = String, Path)), request_body = ChangeProjectRoleRequest, responses((status = 200, body = ProjectRoleAssignmentResponse), (status = 412, body = ApiErrorEnvelope), (status = 428, body = ApiErrorEnvelope)))]
pub(crate) async fn change_admin_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<ChangeProjectRoleRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (organization_id, project_id, assignment_id) = path_payload(path, request_id)?;
    let organization_id = parse_id(&organization_id, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let assignment_id = parse_id(&assignment_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let role = json_payload(payload, request_id)?.role.into();
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let grant = admin_grant::<ManageProjectRoleAssignments>(
        &state,
        &browser,
        request_id,
        organization_id,
        project_id,
    )
    .await?;
    let assignment = platform_role_repository(&state, request_id)?
        .change_project_role_as_admin(grant, &reason, assignment_id, expected, role)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(with_etag(
        StatusCode::OK,
        ProjectRoleAssignmentResponse::from(assignment.clone()),
        assignment.revision.get(),
    ))
}

/// Remove one assignment through a reason-bearing scoped admin route.
#[utoipa::path(delete, path = "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}", tag = "platform-administration", params(("organization_id" = String, Path), ("project_id" = String, Path), ("assignment_id" = String, Path)), responses((status = 204), (status = 412, body = ApiErrorEnvelope), (status = 428, body = ApiErrorEnvelope)))]
pub(crate) async fn remove_admin_project_role(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (organization_id, project_id, assignment_id) = path_payload(path, request_id)?;
    let organization_id = parse_id(&organization_id, request_id)?;
    let project_id = parse_id(&project_id, request_id)?;
    let assignment_id = parse_id(&assignment_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let grant = admin_grant::<ManageProjectRoleAssignments>(
        &state,
        &browser,
        request_id,
        organization_id,
        project_id,
    )
    .await?;
    platform_role_repository(&state, request_id)?
        .remove_project_role_as_admin(grant, &reason, assignment_id, expected)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}
