//! M2.3 organization, membership, and platform-administration HTTP contract.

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
    AddMembershipCommand, AuthFailure, AuthenticatedUserContext, CreateOrganizationCommand,
    CurrentOrganizationRecord, MembershipRecord, OrganizationMemberContext,
    OrganizationOwnerContext, OrganizationPagePosition, OrganizationRecord, Page,
    PlatformAdminContext, PlatformGlobalAdministrationRepository,
    PlatformOrganizationAdministrationRepository, PlatformScope, TenancyFailure,
    TenantOrganizationRepository, UserRecord, UserSelfTenancyRepository,
    authorize_organization_member, authorize_organization_owner, authorize_platform_administrator,
};
use linex_domain::{
    CorrelationId, ErrorCode, MembershipId, NormalizedEmail, OrganizationId, OrganizationName,
    OrganizationRole, OrganizationState, UserId, UserState,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::AuthState;

use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{
        ConditionalError, decode_membership_cursor, decode_organization_cursor,
        encode_membership_cursor, encode_organization_cursor, idempotency, parse_if_match,
        parse_reason,
    },
    error::{ApiError, ApiErrorEnvelope},
};

const DEFAULT_PAGE_SIZE: u16 = 25;
const MAX_PAGE_SIZE: u16 = 100;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationStateDto {
    Active,
    Suspended,
}

impl From<OrganizationState> for OrganizationStateDto {
    fn from(value: OrganizationState) -> Self {
        match value {
            OrganizationState::Active => Self::Active,
            OrganizationState::Suspended => Self::Suspended,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationRoleDto {
    Owner,
    Member,
}

impl From<OrganizationRole> for OrganizationRoleDto {
    fn from(value: OrganizationRole) -> Self {
        match value {
            OrganizationRole::Owner => Self::Owner,
            OrganizationRole::Member => Self::Member,
        }
    }
}

impl From<OrganizationRoleDto> for OrganizationRole {
    fn from(value: OrganizationRoleDto) -> Self {
        match value {
            OrganizationRoleDto::Owner => Self::Owner,
            OrganizationRoleDto::Member => Self::Member,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct OrganizationResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: OrganizationId,
    pub display_name: String,
    pub state: OrganizationStateDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    #[schema(value_type = String, format = "date-time")]
    pub updated_at: linex_domain::UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub suspended_at: Option<linex_domain::UtcTimestamp>,
}

impl From<OrganizationRecord> for OrganizationResponse {
    fn from(value: OrganizationRecord) -> Self {
        Self {
            id: value.id,
            display_name: value.display_name,
            state: value.state.into(),
            revision: value.revision.get(),
            created_at: value.created_at,
            updated_at: value.updated_at,
            suspended_at: value.suspended_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CurrentOrganizationResponse {
    #[serde(flatten)]
    pub organization: OrganizationResponse,
    #[schema(value_type = String, format = "uuid")]
    pub membership_id: MembershipId,
    pub role: OrganizationRoleDto,
    pub membership_revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub membership_created_at: linex_domain::UtcTimestamp,
}

impl From<CurrentOrganizationRecord> for CurrentOrganizationResponse {
    fn from(value: CurrentOrganizationRecord) -> Self {
        Self {
            organization: value.organization.into(),
            membership_id: value.membership_id,
            role: value.role.into(),
            membership_revision: value.membership_revision.get(),
            membership_created_at: value.membership_created_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MembershipResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: MembershipId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub role: OrganizationRoleDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    pub suspended_user: bool,
}

impl From<MembershipRecord> for MembershipResponse {
    fn from(value: MembershipRecord) -> Self {
        Self {
            id: value.id,
            github_login: value.github_login,
            display_name: value.display_name,
            role: value.role.into(),
            revision: value.revision.get(),
            created_at: value.created_at,
            suspended_user: value.user_state == UserState::Suspended,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct AdminMembershipResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: MembershipId,
    #[schema(value_type = String, format = "uuid")]
    pub user_id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub role: OrganizationRoleDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    pub suspended_user: bool,
}

impl From<MembershipRecord> for AdminMembershipResponse {
    fn from(value: MembershipRecord) -> Self {
        Self {
            id: value.id,
            user_id: value.user_id,
            github_login: value.github_login,
            display_name: value.display_name,
            role: value.role.into(),
            revision: value.revision.get(),
            created_at: value.created_at,
            suspended_user: value.user_state == UserState::Suspended,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct UserResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub state: UserStateDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    #[schema(value_type = String, format = "date-time")]
    pub updated_at: linex_domain::UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub suspended_at: Option<linex_domain::UtcTimestamp>,
}

#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UserStateDto {
    Active,
    Suspended,
}

impl From<UserRecord> for UserResponse {
    fn from(value: UserRecord) -> Self {
        Self {
            id: value.id,
            github_login: value.github_login,
            display_name: value.display_name,
            state: match value.state {
                UserState::Active => UserStateDto::Active,
                UserState::Suspended => UserStateDto::Suspended,
            },
            revision: value.revision.get(),
            created_at: value.created_at,
            updated_at: value.updated_at,
            suspended_at: value.suspended_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct OrganizationPageResponse {
    pub items: Vec<OrganizationResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct CurrentOrganizationPageResponse {
    pub items: Vec<CurrentOrganizationResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct MembershipPageResponse {
    pub items: Vec<MembershipResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AdminMembershipPageResponse {
    pub items: Vec<AdminMembershipResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct PageQuery {
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u16>,
    #[param(max_length = 512)]
    pub cursor: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameOrganizationRequest {
    #[schema(min_length = 1, max_length = 120)]
    pub display_name: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddMembershipRequest {
    #[schema(format = "email", max_length = 320)]
    pub email: String,
    pub role: OrganizationRoleDto,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeMembershipRequest {
    pub role: OrganizationRoleDto,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateOrganizationRequest {
    #[schema(min_length = 1, max_length = 120)]
    pub display_name: String,
    #[schema(format = "email", max_length = 320)]
    pub first_owner_email: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionRequest {}

#[derive(Serialize, ToSchema)]
pub struct OrganizationCreationResponse {
    pub organization: OrganizationResponse,
    pub first_owner: AdminMembershipResponse,
}

#[derive(Serialize, ToSchema)]
pub struct AdminConfigurationResponse {
    pub platform_admin_allowlist_fingerprint: String,
    pub platform_admin_count: usize,
}

fn user_self_tenancy(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn UserSelfTenancyRepository>, ApiError> {
    state
        .user_self_tenancy
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn tenant_organizations(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn TenantOrganizationRepository>, ApiError> {
    state
        .tenant_organizations
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn platform_global(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn PlatformGlobalAdministrationRepository>, ApiError> {
    state
        .platform_global_administration
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn platform_organization(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn PlatformOrganizationAdministrationRepository>, ApiError> {
    state
        .platform_organization_administration
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

pub(crate) fn authenticated(
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
) -> AuthenticatedUserContext {
    AuthenticatedUserContext::from_authenticated_session(browser.0.user_id, request_id)
}

fn parse_organization(value: &str, request_id: CorrelationId) -> Result<OrganizationId, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn parse_membership(value: &str, request_id: CorrelationId) -> Result<MembershipId, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn parse_user(value: &str, request_id: CorrelationId) -> Result<UserId, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn page_size(query: &PageQuery, request_id: CorrelationId) -> Result<u16, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    Ok(limit)
}

pub(crate) fn conditional_error(error: ConditionalError, request_id: CorrelationId) -> ApiError {
    let code = match error {
        ConditionalError::Invalid => ErrorCode::InvalidRequest,
        ConditionalError::MissingPrecondition => ErrorCode::PreconditionRequired,
        ConditionalError::MissingIdempotencyKey => ErrorCode::IdempotencyKeyRequired,
    };
    ApiError::new(code, request_id)
}

pub(crate) fn tenancy_error(error: TenancyFailure, request_id: CorrelationId) -> ApiError {
    let code = match error {
        TenancyFailure::InvalidInput => ErrorCode::InvalidRequest,
        TenancyFailure::Forbidden => ErrorCode::Forbidden,
        TenancyFailure::NotFound => ErrorCode::NotFound,
        TenancyFailure::OrganizationSuspended => ErrorCode::OrganizationSuspended,
        TenancyFailure::EligibleAccountNotFound => ErrorCode::EligibleAccountNotFound,
        TenancyFailure::MembershipExists => ErrorCode::MembershipExists,
        TenancyFailure::FinalOwnerRequired => ErrorCode::FinalOwnerRequired,
        TenancyFailure::AdministratorLockoutPrevented => ErrorCode::AdministratorLockoutPrevented,
        TenancyFailure::RevisionConflict => ErrorCode::RevisionConflict,
        TenancyFailure::InvalidTransition => ErrorCode::InvalidTransition,
        TenancyFailure::IdempotencyKeyReused => ErrorCode::IdempotencyKeyReused,
        TenancyFailure::Unavailable => ErrorCode::ServiceUnavailable,
        TenancyFailure::Internal => ErrorCode::InternalError,
        TenancyFailure::ProjectRoleAssignmentExists => ErrorCode::ProjectRoleAssignmentExists,
        TenancyFailure::ProjectRoleNotAssignable => ErrorCode::ProjectRoleNotAssignable,
    };
    ApiError::new(code, request_id)
}

fn identity_error(error: AuthFailure, request_id: CorrelationId) -> ApiError {
    let code = match error {
        AuthFailure::PersistenceUnavailable => ErrorCode::ServiceUnavailable,
        _ => ErrorCode::InternalError,
    };
    ApiError::new(code, request_id)
}

pub(crate) async fn member_context(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    organization_id: OrganizationId,
) -> Result<OrganizationMemberContext, ApiError> {
    let authenticated = authenticated(browser, request_id);
    let authorization = user_self_tenancy(state, request_id)?
        .membership_authorization(authenticated, organization_id)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    authorize_organization_member(authenticated, organization_id, authorization)
        .map_err(|error| tenancy_error(error, request_id))
}

pub(crate) async fn owner_context(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    organization_id: OrganizationId,
) -> Result<OrganizationOwnerContext, ApiError> {
    authorize_organization_owner(member_context(state, browser, request_id, organization_id).await?)
        .map_err(|error| tenancy_error(error, request_id))
}

pub(crate) async fn admin_context(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    scope: PlatformScope,
) -> Result<PlatformAdminContext, ApiError> {
    let authenticated = authenticated(browser, request_id);
    let identity = state
        .authenticated_identities
        .get_current(authenticated)
        .await
        .map_err(|error| identity_error(error, request_id))?;
    authorize_platform_administrator(
        authenticated,
        &identity,
        &state.platform_admin_github_ids,
        scope,
    )
    .map_err(|error| tenancy_error(error, request_id))
}

fn json_payload<T>(
    payload: Result<Json<T>, JsonRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Json(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))
}

fn query_payload<T>(
    payload: Result<Query<T>, QueryRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Query(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))
}

fn id_path_payload<T>(
    payload: Result<Path<T>, PathRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    payload
        .map(|Path(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}

fn admin_membership_idempotency(
    headers: &HeaderMap,
    email: &NormalizedEmail,
    role: OrganizationRole,
    reason: &linex_domain::AdministrativeReason,
) -> Result<linex_application::IdempotencyInput, ConditionalError> {
    let canonical = format!("{}\n{}\n{}", email.as_str(), role.as_str(), reason.as_str());
    idempotency(
        headers,
        b"organization.membership.add.admin",
        canonical.as_bytes(),
    )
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

fn page_cursor<T>(
    page: &Page<T>,
    position: impl FnOnce(&T) -> OrganizationPagePosition,
    scope: &str,
) -> Result<Option<String>, ConditionalError> {
    if page.has_more {
        page.items
            .last()
            .map(position)
            .map(|position| encode_organization_cursor(scope, position))
            .transpose()
    } else {
        Ok(None)
    }
}

/// List organizations currently known to the authenticated user.
#[utoipa::path(get, path = "/api/v1/me/organizations", tag = "organizations", params(PageQuery), responses((status = 200, body = CurrentOrganizationPageResponse), (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope)))]
pub(crate) async fn list_current_organizations(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<CurrentOrganizationPageResponse>, ApiError> {
    let query = query_payload(query, request_id)?;
    let limit = page_size(&query, request_id)?;
    let after = decode_organization_cursor(query.cursor.as_deref(), "me")
        .map_err(|error| conditional_error(error, request_id))?;
    let page = user_self_tenancy(&state, request_id)?
        .list_current_organizations(authenticated(&browser, request_id), after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let next_cursor = page_cursor(
        &page,
        |item| OrganizationPagePosition {
            created_at: item.organization.created_at,
            id: item.organization.id,
        },
        "me",
    )
    .map_err(|error| conditional_error(error, request_id))?;
    Ok(Json(CurrentOrganizationPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

/// Return one active organization to one of its members.
#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}", tag = "organizations", params(("organization_id" = String, Path)), responses((status = 200, body = OrganizationResponse), (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn get_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let member = member_context(&state, &browser, request_id, organization_id).await?;
    let result = tenant_organizations(&state, request_id)?
        .get_organization(member)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        OrganizationResponse::from(result),
        revision,
    ))
}

/// Rename an active organization as an Owner.
#[utoipa::path(patch, path = "/api/v1/organizations/{organization_id}", tag = "organizations", params(("organization_id" = String, Path)), request_body = RenameOrganizationRequest, responses((status = 200, body = OrganizationResponse), (status = 412, body = ApiErrorEnvelope), (status = 428, body = ApiErrorEnvelope)))]
pub(crate) async fn rename_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<RenameOrganizationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let payload = json_payload(payload, request_id)?;
    let display_name = OrganizationName::new(&payload.display_name)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let owner = owner_context(&state, &browser, request_id, organization_id).await?;
    let result = tenant_organizations(&state, request_id)?
        .rename_organization_as_owner(owner, expected, display_name)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        OrganizationResponse::from(result),
        revision,
    ))
}

/// List members without exposing verified-email snapshots.
#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/members", tag = "memberships", params(("organization_id" = String, Path), PageQuery), responses((status = 200, body = MembershipPageResponse), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn list_members(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<MembershipPageResponse>, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let query = query_payload(query, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let limit = page_size(&query, request_id)?;
    let after = decode_membership_cursor(query.cursor.as_deref(), organization_id)
        .map_err(|error| conditional_error(error, request_id))?;
    let member = member_context(&state, &browser, request_id, organization_id).await?;
    let page = tenant_organizations(&state, request_id)?
        .list_members(member, after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|item| {
                encode_membership_cursor(
                    organization_id,
                    linex_application::MembershipPagePosition {
                        created_at: item.created_at,
                        id: item.id,
                    },
                )
            })
            .transpose()
            .map_err(|error| conditional_error(error, request_id))?
    } else {
        None
    };
    Ok(Json(MembershipPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

/// Admit one existing active account by exact current verified email.
#[utoipa::path(post, path = "/api/v1/organizations/{organization_id}/members", tag = "memberships", params(("organization_id" = String, Path)), request_body = AddMembershipRequest, responses((status = 201, body = MembershipResponse), (status = 404, body = ApiErrorEnvelope), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn add_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<AddMembershipRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let payload = json_payload(payload, request_id)?;
    let email = NormalizedEmail::new(&payload.email)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let role: OrganizationRole = payload.role.into();
    let canonical = format!("{}\n{}", email.as_str(), role.as_str());
    let idempotency = idempotency(
        &headers,
        b"organization.membership.add.owner",
        canonical.as_bytes(),
    )
    .map_err(|error| conditional_error(error, request_id))?;
    let owner = owner_context(&state, &browser, request_id, organization_id).await?;
    let result = tenant_organizations(&state, request_id)?
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email,
                role,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.membership.revision.get();
    let id = result.membership.id;
    let mut response = with_etag(
        StatusCode::CREATED,
        MembershipResponse::from(result.membership),
        revision,
    );
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&format!(
            "/api/v1/organizations/{organization_id}/members/{id}"
        ))
        .expect("UUID paths are header-safe"),
    );
    Ok(response)
}

/// Change one membership role as an Owner.
#[utoipa::path(patch, path = "/api/v1/organizations/{organization_id}/members/{membership_id}", tag = "memberships", params(("organization_id" = String, Path), ("membership_id" = String, Path)), request_body = ChangeMembershipRequest, responses((status = 200, body = MembershipResponse), (status = 409, body = ApiErrorEnvelope), (status = 412, body = ApiErrorEnvelope)))]
pub(crate) async fn change_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<ChangeMembershipRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (organization_id, membership_id) = id_path_payload(path, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let membership_id = parse_membership(&membership_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let role = json_payload(payload, request_id)?.role.into();
    let owner = owner_context(&state, &browser, request_id, organization_id).await?;
    let result = tenant_organizations(&state, request_id)?
        .change_membership_as_owner(owner, membership_id, expected, role)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        MembershipResponse::from(result),
        revision,
    ))
}

/// Remove one membership as an Owner.
#[utoipa::path(delete, path = "/api/v1/organizations/{organization_id}/members/{membership_id}", tag = "memberships", params(("organization_id" = String, Path), ("membership_id" = String, Path)), responses((status = 204), (status = 409, body = ApiErrorEnvelope), (status = 412, body = ApiErrorEnvelope)))]
pub(crate) async fn remove_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (organization_id, membership_id) = id_path_payload(path, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let membership_id = parse_membership(&membership_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let owner = owner_context(&state, &browser, request_id, organization_id).await?;
    tenant_organizations(&state, request_id)?
        .remove_membership_as_owner(owner, membership_id, expected)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Return a non-secret platform allowlist drift fingerprint.
#[utoipa::path(get, path = "/api/v1/admin/configuration", tag = "platform-administration", responses((status = 200, body = AdminConfigurationResponse), (status = 403, body = ApiErrorEnvelope)))]
pub(crate) async fn admin_configuration(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
) -> Result<Json<AdminConfigurationResponse>, ApiError> {
    let admin = admin_context(&state, &browser, request_id, PlatformScope::Global).await?;
    platform_global(&state, request_id)?
        .audit_configuration_read(admin)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(Json(AdminConfigurationResponse {
        platform_admin_allowlist_fingerprint: state
            .platform_admin_allowlist_fingerprint
            .to_string(),
        platform_admin_count: state.platform_admin_github_ids.len(),
    }))
}

/// List all organizations through the durable-audited platform path.
#[utoipa::path(get, path = "/api/v1/admin/organizations", tag = "platform-administration", params(PageQuery), responses((status = 200, body = OrganizationPageResponse), (status = 403, body = ApiErrorEnvelope)))]
pub(crate) async fn list_admin_organizations(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<OrganizationPageResponse>, ApiError> {
    let query = query_payload(query, request_id)?;
    let limit = page_size(&query, request_id)?;
    let after = decode_organization_cursor(query.cursor.as_deref(), "admin")
        .map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(&state, &browser, request_id, PlatformScope::Global).await?;
    let page = platform_global(&state, request_id)?
        .list_admin_organizations(admin, after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let next_cursor = page_cursor(
        &page,
        |item| OrganizationPagePosition {
            created_at: item.created_at,
            id: item.id,
        },
        "admin",
    )
    .map_err(|error| conditional_error(error, request_id))?;
    Ok(Json(OrganizationPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

/// Atomically create an organization and its first Owner.
#[utoipa::path(post, path = "/api/v1/admin/organizations", tag = "platform-administration", request_body = CreateOrganizationRequest, responses((status = 201, body = OrganizationCreationResponse), (status = 404, body = ApiErrorEnvelope), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn create_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    headers: HeaderMap,
    payload: Result<Json<CreateOrganizationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let payload = json_payload(payload, request_id)?;
    let display_name = OrganizationName::new(&payload.display_name)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let email = NormalizedEmail::new(&payload.first_owner_email)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let canonical = format!("{}\n{}", display_name.as_str(), email.as_str());
    let idempotency = idempotency(&headers, b"organization.create", canonical.as_bytes())
        .map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(&state, &browser, request_id, PlatformScope::Global).await?;
    let result = platform_global(&state, request_id)?
        .create_organization(
            admin,
            CreateOrganizationCommand {
                organization_id: OrganizationId::generate(),
                display_name,
                first_membership_id: MembershipId::generate(),
                first_owner_email: email,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.organization.revision.get();
    let location = format!("/api/v1/admin/organizations/{}", result.organization.id);
    let body = OrganizationCreationResponse {
        organization: result.organization.into(),
        first_owner: result.first_owner.into(),
    };
    let mut response = with_etag(StatusCode::CREATED, body, revision);
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&location).expect("UUID paths are header-safe"),
    );
    Ok(response)
}

async fn scoped_admin_and_reason(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    organization_id: OrganizationId,
    headers: &HeaderMap,
) -> Result<(PlatformAdminContext, linex_domain::AdministrativeReason), ApiError> {
    let reason = parse_reason(headers).map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(
        state,
        browser,
        request_id,
        PlatformScope::Organization(organization_id),
    )
    .await?;
    Ok((admin, reason))
}

/// Inspect one organization through a reason-bearing audited admin path.
#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}", tag = "platform-administration", params(("organization_id" = String, Path)), responses((status = 200, body = OrganizationResponse), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn get_admin_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    let result = platform_organization(&state, request_id)?
        .get_admin_organization(admin, &reason)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        OrganizationResponse::from(result),
        revision,
    ))
}

/// Rename one organization through an audited admin path.
#[utoipa::path(patch, path = "/api/v1/admin/organizations/{organization_id}", tag = "platform-administration", params(("organization_id" = String, Path)), request_body = RenameOrganizationRequest, responses((status = 200, body = OrganizationResponse), (status = 412, body = ApiErrorEnvelope)))]
pub(crate) async fn rename_admin_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<RenameOrganizationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let display_name = OrganizationName::new(&json_payload(payload, request_id)?.display_name)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    let result = platform_organization(&state, request_id)?
        .rename_organization_as_admin(admin, &reason, expected, display_name)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        OrganizationResponse::from(result),
        revision,
    ))
}

async fn transition_organization(
    state: AuthState,
    request_id: CorrelationId,
    browser: AuthenticatedBrowser,
    organization_id: String,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
    target: OrganizationState,
) -> Result<Response, ApiError> {
    let _payload = json_payload(payload, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    let result = platform_organization(&state, request_id)?
        .transition_organization(admin, &reason, expected, target)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        OrganizationResponse::from(result),
        revision,
    ))
}

/// Suspend one organization without revoking global sessions.
#[utoipa::path(post, path = "/api/v1/admin/organizations/{organization_id}/suspend", tag = "platform-administration", params(("organization_id" = String, Path)), request_body = TransitionRequest, responses((status = 200, body = OrganizationResponse), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn suspend_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    transition_organization(
        state,
        request_id,
        browser,
        organization_id,
        headers,
        payload,
        OrganizationState::Suspended,
    )
    .await
}

/// Reactivate one organization.
#[utoipa::path(post, path = "/api/v1/admin/organizations/{organization_id}/reactivate", tag = "platform-administration", params(("organization_id" = String, Path)), request_body = TransitionRequest, responses((status = 200, body = OrganizationResponse), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn reactivate_organization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    transition_organization(
        state,
        request_id,
        browser,
        organization_id,
        headers,
        payload,
        OrganizationState::Active,
    )
    .await
}

/// List organization members through an audited admin path.
#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/members", tag = "platform-administration", params(("organization_id" = String, Path), PageQuery), responses((status = 200, body = AdminMembershipPageResponse), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn list_admin_members(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    query: Result<Query<PageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Json<AdminMembershipPageResponse>, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let query = query_payload(query, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let limit = page_size(&query, request_id)?;
    let after = decode_membership_cursor(query.cursor.as_deref(), organization_id)
        .map_err(|error| conditional_error(error, request_id))?;
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    let page = platform_organization(&state, request_id)?
        .list_admin_members(admin, &reason, after, limit)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|item| {
                encode_membership_cursor(
                    organization_id,
                    linex_application::MembershipPagePosition {
                        created_at: item.created_at,
                        id: item.id,
                    },
                )
            })
            .transpose()
            .map_err(|error| conditional_error(error, request_id))?
    } else {
        None
    };
    Ok(Json(AdminMembershipPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}

/// Add an existing account through an audited admin path.
#[utoipa::path(post, path = "/api/v1/admin/organizations/{organization_id}/members", tag = "platform-administration", params(("organization_id" = String, Path)), request_body = AddMembershipRequest, responses((status = 201, body = AdminMembershipResponse), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn add_admin_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    organization_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<AddMembershipRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let organization_id = id_path_payload(organization_id, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let payload = json_payload(payload, request_id)?;
    let email = NormalizedEmail::new(&payload.email)
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    let role: OrganizationRole = payload.role.into();
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let idempotency = admin_membership_idempotency(&headers, &email, role, &reason)
        .map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(
        &state,
        &browser,
        request_id,
        PlatformScope::Organization(organization_id),
    )
    .await?;
    let result = platform_organization(&state, request_id)?
        .add_membership_as_admin(
            admin,
            &reason,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email,
                role,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.membership.revision.get();
    let id = result.membership.id;
    let mut response = with_etag(
        StatusCode::CREATED,
        AdminMembershipResponse::from(result.membership),
        revision,
    );
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&format!(
            "/api/v1/admin/organizations/{organization_id}/members/{id}"
        ))
        .expect("UUID paths are header-safe"),
    );
    Ok(response)
}

/// Change a membership through an audited admin path.
#[utoipa::path(patch, path = "/api/v1/admin/organizations/{organization_id}/members/{membership_id}", tag = "platform-administration", params(("organization_id" = String, Path), ("membership_id" = String, Path)), request_body = ChangeMembershipRequest, responses((status = 200, body = AdminMembershipResponse), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn change_admin_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<ChangeMembershipRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (organization_id, membership_id) = id_path_payload(path, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let membership_id = parse_membership(&membership_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let role = json_payload(payload, request_id)?.role.into();
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    let result = platform_organization(&state, request_id)?
        .change_membership_as_admin(admin, &reason, membership_id, expected, role)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        AdminMembershipResponse::from(result),
        revision,
    ))
}

/// Remove a membership through an audited admin path.
#[utoipa::path(delete, path = "/api/v1/admin/organizations/{organization_id}/members/{membership_id}", tag = "platform-administration", params(("organization_id" = String, Path), ("membership_id" = String, Path)), responses((status = 204), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn remove_admin_member(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let (organization_id, membership_id) = id_path_payload(path, request_id)?;
    let organization_id = parse_organization(&organization_id, request_id)?;
    let membership_id = parse_membership(&membership_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let (admin, reason) =
        scoped_admin_and_reason(&state, &browser, request_id, organization_id, &headers).await?;
    platform_organization(&state, request_id)?
        .remove_membership_as_admin(admin, &reason, membership_id, expected)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Inspect a user by an already known internal ID through an audited admin path.
#[utoipa::path(get, path = "/api/v1/admin/users/{user_id}", tag = "platform-administration", params(("user_id" = String, Path)), responses((status = 200, body = UserResponse), (status = 404, body = ApiErrorEnvelope)))]
pub(crate) async fn get_admin_user(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    user_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let user_id = id_path_payload(user_id, request_id)?;
    let user_id = parse_user(&user_id, request_id)?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(&state, &browser, request_id, PlatformScope::Global).await?;
    let result = platform_global(&state, request_id)?
        .get_admin_user(admin, &reason, user_id)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        UserResponse::from(result),
        revision,
    ))
}

async fn transition_user(
    state: AuthState,
    request_id: CorrelationId,
    browser: AuthenticatedBrowser,
    user_id: String,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
    target: UserState,
) -> Result<Response, ApiError> {
    let _payload = json_payload(payload, request_id)?;
    let user_id = parse_user(&user_id, request_id)?;
    let expected =
        parse_if_match(&headers).map_err(|error| conditional_error(error, request_id))?;
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request_id))?;
    let admin = admin_context(&state, &browser, request_id, PlatformScope::Global).await?;
    let configured = state
        .platform_admin_github_ids
        .iter()
        .copied()
        .collect::<Vec<_>>();
    let result = platform_global(&state, request_id)?
        .transition_user(admin, &reason, user_id, expected, target, &configured)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = result.revision.get();
    Ok(with_etag(
        StatusCode::OK,
        UserResponse::from(result),
        revision,
    ))
}

/// Suspend a user atomically with all-session revocation and audit.
#[utoipa::path(post, path = "/api/v1/admin/users/{user_id}/suspend", tag = "platform-administration", params(("user_id" = String, Path)), request_body = TransitionRequest, responses((status = 200, body = UserResponse), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn suspend_user(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    user_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let user_id = id_path_payload(user_id, request_id)?;
    transition_user(
        state,
        request_id,
        browser,
        user_id,
        headers,
        payload,
        UserState::Suspended,
    )
    .await
}

/// Reactivate a user without reviving old sessions.
#[utoipa::path(post, path = "/api/v1/admin/users/{user_id}/reactivate", tag = "platform-administration", params(("user_id" = String, Path)), request_body = TransitionRequest, responses((status = 200, body = UserResponse), (status = 409, body = ApiErrorEnvelope)))]
pub(crate) async fn reactivate_user(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    user_id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<TransitionRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let user_id = id_path_payload(user_id, request_id)?;
    transition_user(
        state,
        request_id,
        browser,
        user_id,
        headers,
        payload,
        UserState::Active,
    )
    .await
}

// Keep a direct reference in this module so generated OpenAPI includes the
// shared error envelope even when individual response annotations are compact.
const _: Option<ApiErrorEnvelope> = None;

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};
    use linex_domain::{AdministrativeReason, CorrelationId, NormalizedEmail, OrganizationRole};

    use super::{
        MAX_PAGE_SIZE, OrganizationRoleDto, PageQuery, admin_membership_idempotency, page_size,
    };

    #[test]
    fn pagination_bounds_and_role_conversion_are_closed() {
        assert_eq!(
            OrganizationRole::from(OrganizationRoleDto::Owner),
            OrganizationRole::Owner
        );
        let request_id = CorrelationId::generate();
        assert!(
            page_size(
                &PageQuery {
                    limit: Some(MAX_PAGE_SIZE),
                    cursor: None
                },
                request_id
            )
            .is_ok()
        );
        assert!(
            page_size(
                &PageQuery {
                    limit: Some(MAX_PAGE_SIZE + 1),
                    cursor: None
                },
                request_id
            )
            .is_err()
        );
    }

    #[test]
    fn admin_membership_fingerprint_binds_the_normalized_reason() {
        let mut headers = HeaderMap::new();
        headers.insert(
            super::super::conditional::IDEMPOTENCY_KEY,
            HeaderValue::from_static("admin-membership-key"),
        );
        let email = NormalizedEmail::new("owner@example.invalid").unwrap();
        let normalized = AdministrativeReason::new("  incident investigation  ").unwrap();
        let same_normalized = AdministrativeReason::new("incident investigation").unwrap();
        let changed = AdministrativeReason::new("customer support request").unwrap();

        let first =
            admin_membership_idempotency(&headers, &email, OrganizationRole::Member, &normalized)
                .unwrap();
        let replay = admin_membership_idempotency(
            &headers,
            &email,
            OrganizationRole::Member,
            &same_normalized,
        )
        .unwrap();
        let different_reason =
            admin_membership_idempotency(&headers, &email, OrganizationRole::Member, &changed)
                .unwrap();

        assert_eq!(first, replay);
        assert_eq!(first.key_hash, different_reason.key_hash);
        assert_ne!(
            first.request_fingerprint,
            different_reason.request_fingerprint
        );
    }
}
