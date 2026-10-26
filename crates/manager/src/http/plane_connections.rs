//! Write-only Plane credentials and safe, pollable connection DTOs.
use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{idempotency, parse_if_match, parse_reason},
    error::ApiError,
    organizations::{admin_context, conditional_error, owner_context, tenancy_error},
};
use crate::auth::AuthState;
use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    ProtocolSecret,
    connections::{
        ConnectionAuthority, ConnectionHealth, ConnectionMetadata, ConnectionOperationKind,
        ConnectionOperationRecord, ConnectionOperationState, ConnectionRecord, CreateConnection,
        CredentialBinding, CredentialType, service,
    },
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, CredentialVersionId, ErrorCode, OrganizationId,
    ProviderConnectionId,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::{IntoParams, ToSchema};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy)]
pub enum AccessPath {
    Owner,
    Administrator,
}

#[derive(Serialize, ToSchema)]
pub struct PlaneConnectionResponse {
    #[schema(value_type=String,format="uuid")]
    pub id: ProviderConnectionId,
    pub display_name: String,
    pub workspace_slug: String,
    pub revision: i64,
    #[schema(value_type=String,format="date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    #[schema(value_type=Option<String>,format="date-time")]
    pub removed_at: Option<linex_domain::UtcTimestamp>,
    pub health: String,
    #[schema(value_type=Option<String>,format="date-time")]
    pub checked_at: Option<linex_domain::UtcTimestamp>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub retry_at: Option<linex_domain::UtcTimestamp>,
}
impl From<ConnectionRecord> for PlaneConnectionResponse {
    fn from(record: ConnectionRecord) -> Self {
        Self {
            id: record.id,
            display_name: record.display_name,
            workspace_slug: record.workspace_slug,
            revision: record.revision.get(),
            created_at: record.created_at,
            removed_at: record.removed_at,
            health: record.health.as_str().to_owned(),
            checked_at: record.checked_at,
            retry_at: record.retry_at,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct PlaneConnectionPageResponse {
    pub items: Vec<PlaneConnectionResponse>,
    pub next_cursor: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct PlaneDiscoveredProjectResponse {
    pub id: String,
    pub name: String,
}
#[derive(Serialize, ToSchema)]
pub struct PlaneOperationResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_url: Option<String>,
    #[schema(value_type=String,format="uuid")]
    pub id: ConnectionOperationId,
    #[schema(value_type=String,format="uuid")]
    pub connection_id: ProviderConnectionId,
    pub kind: String,
    pub state: String,
    pub health: String,
    pub workspace_slug: String,
    #[schema(value_type=String,format="date-time")]
    pub created_at: linex_domain::UtcTimestamp,
    #[schema(value_type=Option<String>,format="date-time")]
    pub finished_at: Option<linex_domain::UtcTimestamp>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub retry_at: Option<linex_domain::UtcTimestamp>,
    pub projects: Vec<PlaneDiscoveredProjectResponse>,
    pub complete: bool,
}
impl From<ConnectionOperationRecord> for PlaneOperationResponse {
    fn from(record: ConnectionOperationRecord) -> Self {
        Self {
            error_code: if record.state == ConnectionOperationState::Canceled {
                Some("forbidden")
            } else {
                match record.health {
                    ConnectionHealth::Unchecked | ConnectionHealth::Healthy => None,
                    ConnectionHealth::Denied => Some("provider_permission_missing"),
                    ConnectionHealth::Missing => Some("not_found"),
                    ConnectionHealth::RateLimited => Some("provider_rate_limited"),
                    ConnectionHealth::Unavailable => Some("service_unavailable"),
                    ConnectionHealth::InvalidResponse => Some("provider_invalid_response"),
                }
            },
            connection_url: None,
            id: record.id,
            connection_id: record.connection_id,
            kind: record.kind.as_str().to_owned(),
            state: record.state.as_str().to_owned(),
            health: record.health.as_str().to_owned(),
            workspace_slug: record.workspace_slug,
            created_at: record.created_at,
            finished_at: record.finished_at,
            retry_at: record.retry_at,
            projects: record
                .projects
                .into_iter()
                .map(|p| PlaneDiscoveredProjectResponse {
                    id: p.id,
                    name: p.name,
                })
                .collect(),
            complete: record.complete,
        }
    }
}

fn operation_response(
    record: ConnectionOperationRecord,
    organization_id: OrganizationId,
    mode: AccessPath,
) -> PlaneOperationResponse {
    let prefix = match mode {
        AccessPath::Owner => "/api/v1/organizations",
        AccessPath::Administrator => "/api/v1/admin/organizations",
    };
    let url = format!(
        "{prefix}/{organization_id}/connections/plane/{}",
        record.connection_id
    );
    let mut response = PlaneOperationResponse::from(record);
    response.connection_url = Some(url);
    response
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePlaneConnectionRequest {
    #[schema(min_length = 1, max_length = 128)]
    pub display_name: String,
    #[schema(min_length = 1, max_length = 80)]
    pub workspace_slug: String,
    #[schema(write_only = true, min_length = 1, max_length = 4096)]
    pub api_key: String,
}
impl Drop for CreatePlaneConnectionRequest {
    fn drop(&mut self) {
        self.api_key.zeroize();
    }
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestPlaneOperationRequest {
    pub kind: PlaneOperationKind,
    pub workspace_slug: String,
}
#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaneOperationKind {
    Test,
    Discover,
}
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct PlanePageQuery {
    pub limit: Option<u16>,
    pub cursor: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Cursor {
    v: u8,
    organization_id: OrganizationId,
    after: ProviderConnectionId,
    limit: u16,
}

fn service(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<service::ConnectionService>, ApiError> {
    state
        .plane_connections
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}
fn path<T>(
    value: Result<Path<T>, PathRejection>,
    request_id: CorrelationId,
) -> Result<T, ApiError> {
    value
        .map(|Path(v)| v)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}
fn parse<T: std::str::FromStr>(value: &str, request_id: CorrelationId) -> Result<T, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))
}
async fn authority(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    request_id: CorrelationId,
    org: OrganizationId,
    mode: AccessPath,
    headers: &HeaderMap,
) -> Result<ConnectionAuthority, ApiError> {
    match mode {
        AccessPath::Owner => Ok(ConnectionAuthority::Owner(
            owner_context(state, browser, request_id, org).await?,
        )),
        AccessPath::Administrator => Ok(ConnectionAuthority::Administrator {
            context: admin_context(
                state,
                browser,
                request_id,
                linex_application::PlatformScope::Organization(org),
            )
            .await?,
            reason: parse_reason(headers).map_err(|e| conditional_error(e, request_id))?,
        }),
    }
}
fn etag(value: PlaneConnectionResponse) -> Response {
    let tag = format!("\"rev-{}\"", value.revision);
    ([(header::ETAG, tag)], Json(value)).into_response()
}
fn drive(
    service: Arc<service::ConnectionService>,
    authority: ConnectionAuthority,
    c: ProviderConnectionId,
    o: ConnectionOperationId,
) {
    tokio::spawn(async move {
        // An expired attempt is recoverable by any replica; bounded task count is
        // established by the durable per-connection pending-operation admission.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(75),
            service.run(authority, c, o),
        )
        .await;
    });
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/plane",operation_id="list_plane_connections",tag="plane-connections",params(("organization_id"=String,Path),PlanePageQuery),responses((status=200,body=PlaneConnectionPageResponse)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn list_plane_connections(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    query_input: Result<Query<PlanePageQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(p, request_id)?, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    let service = service(&state, request_id)?;
    let Query(query_input) =
        query_input.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let limit = query_input.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    let after = query_input
        .cursor
        .map(|v| {
            if v.len() > 512 {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            let bytes = URL_SAFE_NO_PAD
                .decode(v)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            let c: Cursor = serde_json::from_slice(&bytes)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            if c.v != 1 || c.organization_id != org || c.limit != limit {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            Ok(c.after)
        })
        .transpose()?;
    let page = service
        .repository
        .list(authorized, after, limit)
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|v| {
                serde_json::to_vec(&Cursor {
                    v: 1,
                    organization_id: org,
                    after: v.id,
                    limit,
                })
                .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
            })
            .transpose()
            .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?
    } else {
        None
    };
    Ok(Json(PlaneConnectionPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
    })
    .into_response())
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/plane",operation_id="create_plane_connection",tag="plane-connections",params(("organization_id"=String,Path),("Idempotency-Key"=String,Header)),request_body=CreatePlaneConnectionRequest,responses((status=201,body=PlaneConnectionResponse)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn create_plane_connection(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<CreatePlaneConnectionRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(p, request_id)?, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    let service = service(&state, request_id)?;
    let Json(mut body) =
        payload.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let metadata = ConnectionMetadata::new(&body.display_name, body.workspace_slug.clone())
        .map_err(|_| ApiError::new(ErrorCode::ValidationFailed, request_id))?;
    if body.api_key.is_empty()
        || body.api_key.len() > 4096
        || !body.api_key.bytes().all(|c| (33..=126).contains(&c))
        || metadata.display_name().contains(&body.api_key)
        || metadata.workspace_slug().contains(&body.api_key)
    {
        return Err(ApiError::new(ErrorCode::ValidationFailed, request_id));
    }
    let secret = ProtocolSecret::new(std::mem::take(&mut body.api_key).into_bytes());
    let mut canonical = Zeroizing::new(
        serde_json::to_vec(&(
            metadata.display_name(),
            metadata.workspace_slug(),
            matches!(mode, AccessPath::Administrator),
            authorized.audit_reason(),
        ))
        .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?,
    );
    canonical.extend_from_slice(secret.expose());
    let input = idempotency(&headers, b"plane.connection.create", &canonical)
        .map_err(|e| conditional_error(e, request_id))?;
    let id = ProviderConnectionId::generate();
    let version_id = CredentialVersionId::generate();
    let envelope = service
        .encryption
        .encrypt(
            CredentialBinding {
                organization_id: org,
                connection_id: id,
                version_id,
                credential_type: CredentialType::TicketApiKey,
            },
            &secret,
        )
        .map_err(|_| ApiError::new(ErrorCode::ServiceUnavailable, request_id))?;
    let value = service
        .repository
        .create(
            authorized,
            CreateConnection {
                id,
                version_id,
                metadata,
                envelope,
                idempotency: input,
            },
        )
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    let mut response = etag(value.into());
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/plane/{connection_id}",operation_id="read_plane_connection",tag="plane-connections",params(("organization_id"=String,Path),("connection_id"=String,Path)),responses((status=200,body=PlaneConnectionResponse)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn read_plane_connection(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, id) = path(p, request_id)?;
    let org = parse(&org, request_id)?;
    let id = parse(&id, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    Ok(etag(
        service(&state, request_id)?
            .repository
            .read(authorized, id)
            .await
            .map_err(|e| tenancy_error(e, request_id))?
            .into(),
    ))
}

#[utoipa::path(delete,path="/api/v1/organizations/{organization_id}/connections/plane/{connection_id}",operation_id="remove_plane_connection",tag="plane-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("If-Match"=String,Header)),responses((status=204)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn remove_plane_connection(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, id) = path(p, request_id)?;
    let org = parse(&org, request_id)?;
    let id = parse(&id, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    service(&state, request_id)?
        .repository
        .remove(authorized, id, expected)
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations",operation_id="request_plane_operation",tag="plane-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),request_body=RequestPlaneOperationRequest,responses((status=202,body=PlaneOperationResponse)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn request_plane_operation(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<RequestPlaneOperationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, id) = path(p, request_id)?;
    let org = parse(&org, request_id)?;
    let id: ProviderConnectionId = parse(&id, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    let service = service(&state, request_id)?;
    let Json(body) = payload.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, request_id))?;
    let kind = match body.kind {
        PlaneOperationKind::Test => ConnectionOperationKind::Test,
        PlaneOperationKind::Discover => ConnectionOperationKind::Discover,
    };
    let canonical = serde_json::to_vec(&(
        id,
        expected.get(),
        kind.as_str(),
        &body.workspace_slug,
        matches!(mode, AccessPath::Administrator),
        authorized.audit_reason(),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?;
    let input = idempotency(&headers, b"plane.connection.operation", &canonical)
        .map_err(|e| conditional_error(e, request_id))?;
    let value = service
        .repository
        .request_operation(
            authorized.clone(),
            id,
            expected,
            kind,
            body.workspace_slug,
            input,
        )
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    drive(service, authorized, id, value.id);
    Ok((
        StatusCode::ACCEPTED,
        Json(operation_response(value, org, mode)),
    )
        .into_response())
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}",operation_id="read_plane_operation",tag="plane-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("operation_id"=String,Path)),responses((status=200,body=PlaneOperationResponse)))]
/// # Errors
/// Maps authorization, protocol, validation and persistence failures to the safe API envelope.
pub async fn read_plane_operation(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, c, o) = path(p, request_id)?;
    let org = parse(&org, request_id)?;
    let c = parse(&c, request_id)?;
    let o = parse(&o, request_id)?;
    let authorized = authority(&state, &browser, request_id, org, mode, &headers).await?;
    let service = service(&state, request_id)?;
    let value = service
        .repository
        .operation(authorized.clone(), c, o)
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    if !value.state.terminal() {
        drive(service, authorized, c, o);
    }
    Ok(Json(operation_response(value, org, mode)).into_response())
}
