//! Discovery uses the existing App redirect and a purpose-bound browser proof.
use super::{
    AccessPath, ApiError, Arc, AuthState, AuthenticatedBrowser, BrowserProof, Callback,
    ConnectionAuthority, ConnectionOperationId, CorrelationId, CredentialVersionId, ErrorCode,
    Extension, HeaderMap, IntoResponse, Json, JsonRejection, OrganizationId, Path, PathRejection,
    ProviderConnectionId, Response, State, StatusCode, authority, conditional_error, cookie,
    encode, hash_secret, header, idempotency, new_material, numeric_id, parse, path,
    pkce_challenge, proof, tenancy_error,
};
use crate::http::github_connections::{
    GitPageQuery,
    cursor::{self, Cursor},
};
use axum::extract::{Query, rejection::QueryRejection};
use linex_application::{
    connections::ConnectionOperationState,
    git_connections::{
        discovery::{
            DiscoveryCandidate, GitDiscoveryOutcome, GitDiscoveryRecord, GitDiscoveryService,
            StartGitDiscovery,
        },
        state::{GitHealthCode, GitProtocolHashes, GitProtocolMaterial},
    },
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeroize::Zeroizing;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartGitDiscoveryRequest {}

#[derive(Serialize, ToSchema)]
pub struct GitInstallationChoice {
    installation_id: String,
    account_name: String,
}
impl From<DiscoveryCandidate> for GitInstallationChoice {
    fn from(candidate: DiscoveryCandidate) -> Self {
        Self {
            installation_id: candidate.installation_id.to_string(),
            account_name: candidate.account_name,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct GitDiscoveryResponse {
    #[schema(value_type = String, format = "uuid")]
    discovery_id: ConnectionOperationId,
    state: String,
    health: String,
    expires_at: String,
    installations: Vec<GitInstallationChoice>,
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct StartGitDiscoveryResponse {
    discovery: GitDiscoveryResponse,
    authorization_url: Option<String>,
}

fn discovery_service(
    state: &AuthState,
    id: CorrelationId,
) -> Result<Arc<GitDiscoveryService>, ApiError> {
    state
        .github_discovery
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}

fn encoded_proof(
    authority: &ConnectionAuthority,
    attempt: ConnectionOperationId,
    material: &GitProtocolMaterial,
    id: CorrelationId,
) -> Result<Zeroizing<String>, ApiError> {
    let org = authority
        .organization_id()
        .map_err(|error| tenancy_error(error, id))?;
    let binding = ProviderConnectionId::from_uuid(attempt.as_uuid())
        .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let mut value = proof(org, binding, attempt, material, authority)
        .map_err(|error| tenancy_error(error, id))?;
    value.v = 2;
    encode(&value).map_err(|error| tenancy_error(error, id))
}

fn discovery_hashes(state: &[u8], encoded: &str) -> GitProtocolHashes {
    GitProtocolHashes {
        state: hash_secret(b"github-app-discovery-state-v1", state),
        browser_binding: hash_secret(b"github-app-discovery-browser-v1", encoded.as_bytes()),
    }
}

fn describe(
    record: GitDiscoveryRecord,
    organization: OrganizationId,
    limit: u16,
    after: Option<i64>,
    id: CorrelationId,
) -> Result<GitDiscoveryResponse, ApiError> {
    let mut options = record
        .candidates
        .into_iter()
        .filter(|candidate| after.is_none_or(|after| candidate.installation_id > after))
        .take(usize::from(limit) + 1)
        .collect::<Vec<_>>();
    let next_cursor = if options.len() > usize::from(limit) {
        options.pop();
        let last = options
            .last()
            .ok_or_else(|| ApiError::new(ErrorCode::InternalError, id))?;
        let cursor = Cursor {
            v: 1,
            organization_id: organization,
            connection_id: Some(
                ProviderConnectionId::from_uuid(record.id.as_uuid())
                    .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
            ),
            after: last.installation_id.to_string(),
            limit,
            revision: Some(1),
        };
        Some(cursor.encode(id)?)
    } else {
        None
    };
    Ok(GitDiscoveryResponse {
        discovery_id: record.id,
        state: record.state.as_str().to_owned(),
        health: record.health.as_str().to_owned(),
        expires_at: record.expires_at.to_string(),
        installations: options.into_iter().map(Into::into).collect(),
        next_cursor,
    })
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/github/discoveries",operation_id="start_git_installation_discovery",tag="github-connections",params(("organization_id"=String,Path),("Idempotency-Key"=String,Header)),request_body=StartGitDiscoveryRequest,responses((status=202,body=StartGitDiscoveryResponse)))]
/// # Errors
/// Invalid actor scope, protocol material or idempotency input fails closed.
pub async fn start(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<StartGitDiscoveryRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(p, id)?, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let service = discovery_service(&state, id)?;
    let Json(StartGitDiscoveryRequest {}) =
        body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let app_id = u64::try_from(service.connections.app_id)
        .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let canonical = serde_json::to_vec(&(
        org,
        app_id,
        matches!(mode, AccessPath::Administrator),
        auth.audit_reason(),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let input = idempotency(&headers, b"github.installation.discover", &canonical)
        .map_err(|e| conditional_error(e, id))?;
    let material = new_material(&state, id)?;
    let attempt = ConnectionOperationId::generate();
    let version = CredentialVersionId::generate();
    let encoded = encoded_proof(&auth, attempt, &material, id)?;
    service
        .connections
        .authorization_url(&material, &pkce_challenge(material.verifier()))
        .map_err(|error| tenancy_error(error, id))?;
    let binding =
        GitDiscoveryService::binding(&auth, attempt, version).map_err(|e| tenancy_error(e, id))?;
    let envelope = service
        .connections
        .encryption
        .encrypt(binding, &material.encode())
        .map_err(|_| ApiError::new(ErrorCode::SecretUnavailable, id))?;
    let record = service
        .repository
        .start(
            auth.clone(),
            StartGitDiscovery {
                id: attempt,
                app_id,
                material_version: version,
                envelope,
                hashes: discovery_hashes(material.state().expose(), &encoded),
                idempotency: input,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, id))?;

    let mut protocol_cookie = None;
    let authorization_url = if record.state == ConnectionOperationState::Pending {
        let (binding, envelope) = service
            .repository
            .material(auth.clone(), record.id)
            .await
            .map_err(|error| tenancy_error(error, id))?;
        let plaintext = service
            .connections
            .encryption
            .decrypt(binding, &envelope)
            .map_err(|_| ApiError::new(ErrorCode::SecretUnavailable, id))?;
        let original =
            GitProtocolMaterial::decode(&plaintext).map_err(|error| tenancy_error(error, id))?;
        let value = encoded_proof(&auth, record.id, &original, id)?;
        protocol_cookie = Some(
            cookie(&state, &value, 600)
                .map_err(|()| ApiError::new(ErrorCode::InternalError, id))?,
        );
        Some(
            service
                .connections
                .authorization_url(&original, &pkce_challenge(original.verifier()))
                .map_err(|error| tenancy_error(error, id))?,
        )
    } else {
        None
    };
    let mut response = (
        StatusCode::ACCEPTED,
        Json(StartGitDiscoveryResponse {
            discovery: describe(record, org, 25, None, id)?,
            authorization_url,
        }),
    )
        .into_response();
    if let Some(value) = protocol_cookie {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    Ok(response)
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/connections/github/discoveries/{discovery_id}",operation_id="read_git_installation_discovery",tag="github-connections",params(("organization_id"=String,Path),("discovery_id"=String,Path),GitPageQuery),responses((status=200,body=GitDiscoveryResponse)))]
/// # Errors
/// A discovery attempt and its pages belong to the initiating actor and organization.
pub async fn read(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    q: Result<Query<GitPageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, attempt) = path(p, id)?;
    let org = parse(&org, id)?;
    let attempt: ConnectionOperationId = parse(&attempt, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let service = discovery_service(&state, id)?;
    let Query(page) = q.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let limit = page.limit.unwrap_or(25);
    let cursor_binding = ProviderConnectionId::from_uuid(attempt.as_uuid())
        .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let after = cursor::decode(page.cursor, org, Some(cursor_binding), limit, id)?
        .map(|cursor| {
            if cursor.revision != Some(1) {
                return Err(ApiError::new(ErrorCode::InvalidRequest, id));
            }
            numeric_id(&cursor.after, id)
        })
        .transpose()?;
    let record = service
        .repository
        .read(auth, attempt)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(Json(describe(record, org, limit, after, id)?).into_response())
}

pub(super) async fn claim(
    state: &AuthState,
    auth: ConnectionAuthority,
    proof: &BrowserProof,
    encoded: &str,
    query: Callback,
) -> Result<(), ()> {
    let service = state.github_discovery.clone().ok_or(())?;
    let hashes = discovery_hashes(query.state.expose(), encoded);
    let claim = service
        .repository
        .claim(auth.clone(), proof.operation_id, hashes)
        .await
        .map_err(|_| ())?;
    if let Some(code) = query.code {
        tokio::spawn(async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(75),
                service.finish_claimed(auth, claim, code),
            )
            .await;
        });
    } else {
        service
            .repository
            .finish(
                auth,
                claim.lease,
                GitDiscoveryOutcome::Failed(GitHealthCode::Denied),
            )
            .await
            .map_err(|_| ())?;
    }
    Ok(())
}
