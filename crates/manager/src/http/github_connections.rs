//! Owner and separately audited platform connection transports.
pub mod authorization;
mod cursor;
mod dto;
use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{idempotency, parse_if_match, parse_reason},
    error::ApiError,
    organizations::{admin_context, conditional_error, owner_context, tenancy_error},
    plane_connections::AccessPath,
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
use cursor::Cursor;
pub use dto::*;
use linex_application::{
    connections::ConnectionAuthority,
    git_connections::{service::GitConnectionService, state::GitConnectionRepository},
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, ErrorCode, OrganizationId, ProviderConnectionId, Revision,
};
use std::sync::Arc;

fn path<T>(input: Result<Path<T>, PathRejection>, id: CorrelationId) -> Result<T, ApiError> {
    input
        .map(|Path(v)| v)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}
fn parse<T: std::str::FromStr>(value: &str, id: CorrelationId) -> Result<T, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}
async fn authority(
    state: &AuthState,
    browser: &AuthenticatedBrowser,
    id: CorrelationId,
    org: OrganizationId,
    mode: AccessPath,
    headers: &HeaderMap,
) -> Result<ConnectionAuthority, ApiError> {
    match mode {
        AccessPath::Owner => Ok(ConnectionAuthority::Owner(
            owner_context(state, browser, id, org).await?,
        )),
        AccessPath::Administrator => Ok(ConnectionAuthority::Administrator {
            context: admin_context(
                state,
                browser,
                id,
                linex_application::PlatformScope::Organization(org),
            )
            .await?,
            reason: parse_reason(headers).map_err(|e| conditional_error(e, id))?,
        }),
    }
}
fn repository(
    state: &AuthState,
    id: CorrelationId,
) -> Result<Arc<dyn GitConnectionRepository>, ApiError> {
    state
        .github_repository
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}
fn service(state: &AuthState, id: CorrelationId) -> Result<Arc<GitConnectionService>, ApiError> {
    state
        .github_connections
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}
fn numeric_id(value: &str, id: CorrelationId) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == value)
        .ok_or_else(|| ApiError::new(ErrorCode::ValidationFailed, id))
}
fn drive(
    service: Arc<GitConnectionService>,
    authority: ConnectionAuthority,
    c: ProviderConnectionId,
    op: ConnectionOperationId,
) {
    tokio::spawn(async move {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(75),
            service.run_check(authority, c, op),
        )
        .await;
    });
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/github",operation_id="list_git_connections",tag="github-connections",params(("organization_id"=String,Path),GitPageQuery),responses((status=200,body=GitConnectionPageResponse)))]
/// # Errors
/// Rejects stale authority, malformed pagination and unavailable persistence.
pub async fn list(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    q: Result<Query<GitPageQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(p, id)?, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let Query(q) = q.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let limit = q.limit.unwrap_or(25);
    let after = cursor::decode(q.cursor, org, None, limit, id)?
        .map(|c| parse(&c.after, id))
        .transpose()?;
    let page = repository(&state, id)?
        .list(auth, after, limit)
        .await
        .map_err(|e| tenancy_error(e, id))?;
    let next_cursor = if page.has_more {
        page.items
            .last()
            .map(|r| {
                Cursor {
                    v: 1,
                    organization_id: org,
                    connection_id: None,
                    after: r.id.to_string(),
                    limit,
                    revision: None,
                }
                .encode(id)
            })
            .transpose()?
    } else {
        None
    };
    Ok(Json(GitConnectionPageResponse {
        items: page.items.into_iter().map(Into::into).collect(),
        next_cursor,
        authorization_available: state.github_connections.is_some(),
        discovery_available: state.github_discovery.is_some(),
    })
    .into_response())
}
#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}",operation_id="read_git_connection",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path)),responses((status=200,body=GitConnectionResponse)))]
/// # Errors
/// Invalid and inaccessible identifiers retain non-enumerating behavior.
pub async fn read(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, c) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let r: GitConnectionResponse = repository(&state, id)?
        .read(auth, c)
        .await
        .map_err(|e| tenancy_error(e, id))?
        .into();
    Ok(([(header::ETAG, format!("\"rev-{}\"", r.revision))], Json(r)).into_response())
}
#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}/repositories",operation_id="list_git_repositories",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),GitPageQuery),responses((status=200,body=GitRepositoryPageResponse),(status=412,body=super::error::ApiErrorEnvelope)))]
/// # Errors
/// A cursor belongs to its tenant, connection, page size and selection revision.
pub async fn repositories(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    q: Result<Query<GitPageQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let (org, c) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let Query(q) = q.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let limit = q.limit.unwrap_or(25);
    let cursor = cursor::decode(q.cursor, org, Some(c), limit, id)?;
    let after = cursor
        .as_ref()
        .map(|c| numeric_id(&c.after, id))
        .transpose()?;
    let expected = cursor
        .and_then(|c| c.revision)
        .map(Revision::new)
        .transpose()
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let result = repository(&state, id)?
        .repositories(auth, c, after, limit, expected)
        .await
        .map_err(|e| tenancy_error(e, id))?;
    let next_cursor = if result.page.has_more {
        result
            .page
            .items
            .last()
            .map(|r| {
                Cursor {
                    v: 1,
                    organization_id: org,
                    connection_id: Some(c),
                    after: r.repository.resource.id.as_str().to_owned(),
                    limit,
                    revision: Some(result.revision.get()),
                }
                .encode(id)
            })
            .transpose()?
    } else {
        None
    };
    Ok(Json(GitRepositoryPageResponse {
        items: result.page.items.into_iter().map(Into::into).collect(),
        next_cursor,
        revision: result.revision.get(),
    })
    .into_response())
}
#[utoipa::path(delete,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}",operation_id="remove_git_connection",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("If-Match"=String,Header)),responses((status=204)))]
/// # Errors
/// Requires current authority and an exact connection revision.
pub async fn remove(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, c) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    repository(&state, id)?
        .remove(auth, c, expected)
        .await
        .map_err(|e| tenancy_error(e, id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}/checks",operation_id="request_git_check",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),request_body=GitCheckRequest,responses((status=202,body=GitOperationResponse),(status=409,body=super::error::ApiErrorEnvelope),(status=412,body=super::error::ApiErrorEnvelope),(status=428,body=super::error::ApiErrorEnvelope)))]
/// # Errors
/// Binds request identity to all effect inputs and its administrative audit reason.
pub async fn request_check(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<GitCheckRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, c) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let service = service(&state, id)?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let repository = numeric_id(&body.repository_id, id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    let canonical = serde_json::to_vec(&(
        org,
        c,
        repository,
        expected.get(),
        matches!(mode, AccessPath::Administrator),
        auth.audit_reason(),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let input = idempotency(&headers, b"github.repository.check", &canonical)
        .map_err(|e| conditional_error(e, id))?;
    let op = service
        .repository
        .request_check(auth.clone(), c, repository, expected, input)
        .await
        .map_err(|e| tenancy_error(e, id))?;
    drive(service, auth, c, op.id);
    Ok((StatusCode::ACCEPTED, Json(GitOperationResponse::from(op))).into_response())
}
#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}",operation_id="read_git_operation",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("operation_id"=String,Path)),responses((status=200,body=GitOperationResponse)))]
/// # Errors
/// Reauthorizes each poll and resumes only repository inspection operations.
pub async fn operation(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, c, op) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let op = parse(&op, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let record = repository(&state, id)?
        .operation(auth.clone(), c, op)
        .await
        .map_err(|e| tenancy_error(e, id))?;
    if record.repository_id.is_some()
        && !record.state.terminal()
        && let Some(service) = state.github_connections
    {
        drive(service, auth, c, op);
    }
    Ok(Json(GitOperationResponse::from(record)).into_response())
}
