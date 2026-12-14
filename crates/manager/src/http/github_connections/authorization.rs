//! Browser-bound App consent. Provider codes are consumed only in memory.
#[path = "discovery.rs"]
pub mod discovery;
use super::{
    AccessPath, ApiError, Arc, AuthState, AuthenticatedBrowser, ConnectGitInstallationRequest,
    ConnectionAuthority, ConnectionOperationId, CorrelationId, ErrorCode, Extension,
    GitAuthorizationResponse, GitConnectionService, HeaderMap, IntoResponse, Json, JsonRejection,
    OrganizationId, Path, PathRejection, ProviderConnectionId, RefreshGitInstallationRequest,
    Response, State, StatusCode, authority, conditional_error, header, idempotency, numeric_id,
    parse, parse_if_match, path, service, tenancy_error,
};
use crate::auth::{encode_secret, hash_secret, pkce_challenge};
use crate::http::{browser_session::authenticate_headers, request_context::RequestMetadata};
use axum::{extract::RawQuery, http::HeaderValue};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::git_connections::state::{GitConnectionRecord, GitOperationRecord};
use linex_application::{
    ProtocolSecret,
    connections::{CredentialBinding, CredentialType},
    git_connections::state::{
        CreateGitAuthorization, GitAuthorizationMode, GitAuthorizationOutcome, GitHealthCode,
        GitProtocolHashes, GitProtocolMaterial,
    },
};
use linex_domain::CredentialVersionId;
use linex_provider_github::GITHUB_OAUTH_ISSUER;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use zeroize::{Zeroize, Zeroizing};
const COOKIE: &str = "linex_github_app";
const SECURE_COOKIE: &str = "__Host-linex_github_app";
const MAX_COOKIE: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserProof {
    v: u8,
    organization_id: OrganizationId,
    connection_id: ProviderConnectionId,
    operation_id: ConnectionOperationId,
    browser_binding: String,
    administrative_reason: Option<String>,
}
impl Drop for BrowserProof {
    fn drop(&mut self) {
        self.browser_binding.zeroize();
        if let Some(reason) = &mut self.administrative_reason {
            reason.zeroize();
        }
    }
}
fn proof(
    org: OrganizationId,
    c: ProviderConnectionId,
    op: ConnectionOperationId,
    material: &GitProtocolMaterial,
    a: &ConnectionAuthority,
) -> Result<BrowserProof, linex_application::TenancyFailure> {
    Ok(BrowserProof {
        v: 1,
        organization_id: org,
        connection_id: c,
        operation_id: op,
        browser_binding: std::str::from_utf8(material.browser_binding().expose())
            .map_err(|_| linex_application::TenancyFailure::Internal)?
            .to_owned(),
        administrative_reason: a.audit_reason().map(str::to_owned),
    })
}
fn encode(proof: &BrowserProof) -> Result<Zeroizing<String>, linex_application::TenancyFailure> {
    let bytes = Zeroizing::new(
        serde_json::to_vec(proof).map_err(|_| linex_application::TenancyFailure::Internal)?,
    );
    let encoded = Zeroizing::new(URL_SAFE_NO_PAD.encode(&*bytes));
    if encoded.len() > MAX_COOKIE {
        return Err(linex_application::TenancyFailure::InvalidInput);
    }
    Ok(encoded)
}
fn hashes(material: &GitProtocolMaterial, encoded: &str) -> GitProtocolHashes {
    GitProtocolHashes {
        state: hash_secret(b"github-app-state-v1", material.state().expose()),
        browser_binding: hash_secret(b"github-app-browser-v1", encoded.as_bytes()),
    }
}
fn cookie(state: &AuthState, value: &str, age: u16) -> Result<HeaderValue, ()> {
    let name = if state.session_cookie_secure {
        SECURE_COOKIE
    } else {
        COOKIE
    };
    let secure = if state.session_cookie_secure {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Lax{secure}"
    ))
    .map_err(|_| ())
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/github",operation_id="connect_git_installation",tag="github-connections",params(("organization_id"=String,Path),("Idempotency-Key"=String,Header)),request_body=ConnectGitInstallationRequest,responses((status=202,body=GitAuthorizationResponse),(status=409,body=super::super::error::ApiErrorEnvelope)))]
/// # Errors
/// Creates a single-use encrypted authorization attempt under current authority.
pub async fn connect(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<ConnectGitInstallationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(p, id)?, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let service = service(&state, id)?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let installation_id = numeric_id(&body.installation_id, id)?;
    let display_name = body.display_name.trim().to_owned();
    let canonical = serde_json::to_vec(&(
        org,
        service.app_id,
        installation_id,
        &display_name,
        matches!(mode, AccessPath::Administrator),
        auth.audit_reason(),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let input = idempotency(&headers, b"github.installation.authorize", &canonical)
        .map_err(|e| conditional_error(e, id))?;
    start(
        &state,
        service,
        auth,
        GitAuthorizationMode::Connect {
            id: ProviderConnectionId::generate(),
            installation_id,
            display_name,
        },
        input,
        id,
    )
    .await
}
#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/connections/github/{connection_id}/authorizations",operation_id="refresh_git_installation",tag="github-connections",params(("organization_id"=String,Path),("connection_id"=String,Path),("If-Match"=String,Header),("Idempotency-Key"=String,Header)),request_body=RefreshGitInstallationRequest,responses((status=202,body=GitAuthorizationResponse),(status=409,body=super::super::error::ApiErrorEnvelope),(status=412,body=super::super::error::ApiErrorEnvelope),(status=428,body=super::super::error::ApiErrorEnvelope)))]
/// # Errors
/// Refresh requires the current connection revision and fresh App consent.
pub async fn refresh(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(id): Extension<CorrelationId>,
    Extension(mode): Extension<AccessPath>,
    p: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<RefreshGitInstallationRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, c) = path(p, id)?;
    let org = parse(&org, id)?;
    let c = parse(&c, id)?;
    let auth = authority(&state, &browser, id, org, mode, &headers).await?;
    let service = service(&state, id)?;
    let _ = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    let canonical = serde_json::to_vec(&(
        org,
        service.app_id,
        c,
        expected.get(),
        matches!(mode, AccessPath::Administrator),
        auth.audit_reason(),
    ))
    .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let input = idempotency(&headers, b"github.installation.authorize", &canonical)
        .map_err(|e| conditional_error(e, id))?;
    start(
        &state,
        service,
        auth,
        GitAuthorizationMode::Refresh { id: c, expected },
        input,
        id,
    )
    .await
}
async fn start(
    state: &AuthState,
    service: Arc<GitConnectionService>,
    auth: ConnectionAuthority,
    mode: GitAuthorizationMode,
    input: linex_application::IdempotencyInput,
    id: CorrelationId,
) -> Result<Response, ApiError> {
    let org = auth.organization_id().map_err(|e| tenancy_error(e, id))?;
    let c = match &mode {
        GitAuthorizationMode::Connect { id, .. } | GitAuthorizationMode::Refresh { id, .. } => *id,
    };
    let material = new_material(state, id)?;
    let op = ConnectionOperationId::generate();
    let version = CredentialVersionId::generate();
    let encoded = encode(&proof(org, c, op, &material, &auth).map_err(|e| tenancy_error(e, id))?)
        .map_err(|e| tenancy_error(e, id))?;
    // Validate URL/configuration before committing a new attempt.
    service
        .authorization_url(&material, &pkce_challenge(material.verifier()))
        .map_err(|e| tenancy_error(e, id))?;
    let envelope = service
        .encryption
        .encrypt(
            CredentialBinding {
                organization_id: org,
                connection_id: c,
                version_id: version,
                credential_type: CredentialType::GitAppAuthorizationMaterial,
            },
            &material.encode(),
        )
        .map_err(|_| ApiError::new(ErrorCode::SecretUnavailable, id))?;
    let (connection, operation) = service
        .repository
        .start_authorization(
            auth.clone(),
            CreateGitAuthorization {
                mode,
                id: op,
                verifier_version: version,
                envelope,
                hashes: hashes(&material, &encoded),
                idempotency: input,
                app_id: service.app_id,
            },
        )
        .await
        .map_err(|e| tenancy_error(e, id))?;
    authorization_response(state, service, auth, connection, operation, id).await
}

fn new_material(state: &AuthState, id: CorrelationId) -> Result<GitProtocolMaterial, ApiError> {
    GitProtocolMaterial::new(
        encode_secret(
            &state
                .random
                .bytes(32)
                .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
        ),
        encode_secret(
            &state
                .random
                .bytes(32)
                .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
        ),
        encode_secret(
            &state
                .random
                .bytes(32)
                .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
        ),
    )
    .map_err(|e| tenancy_error(e, id))
}

async fn authorization_response(
    state: &AuthState,
    service: Arc<GitConnectionService>,
    auth: ConnectionAuthority,
    connection: GitConnectionRecord,
    operation: GitOperationRecord,
    id: CorrelationId,
) -> Result<Response, ApiError> {
    let org = auth.organization_id().map_err(|e| tenancy_error(e, id))?;
    let mut cookie_header = None;
    let authorization_url = if operation.state
        == linex_application::connections::ConnectionOperationState::Pending
    {
        // Read the original encrypted material after idempotency resolution;
        // newly generated IDs/randomness must never replace an existing attempt.
        let (binding, envelope) = service
            .repository
            .authorization_material(auth.clone(), connection.id, operation.id)
            .await
            .map_err(|e| tenancy_error(e, id))?;
        let plain = service
            .encryption
            .decrypt(binding, &envelope)
            .map_err(|_| ApiError::new(ErrorCode::SecretUnavailable, id))?;
        let original = GitProtocolMaterial::decode(&plain).map_err(|e| tenancy_error(e, id))?;
        let value = encode(
            &proof(org, connection.id, operation.id, &original, &auth)
                .map_err(|e| tenancy_error(e, id))?,
        )
        .map_err(|e| tenancy_error(e, id))?;
        cookie_header = Some(
            cookie(state, &value, 600).map_err(|()| ApiError::new(ErrorCode::InternalError, id))?,
        );
        Some(
            service
                .authorization_url(&original, &pkce_challenge(original.verifier()))
                .map_err(|e| tenancy_error(e, id))?,
        )
    } else {
        None
    };
    let mut response = (
        StatusCode::ACCEPTED,
        Json(GitAuthorizationResponse {
            connection: connection.into(),
            operation: operation.into(),
            authorization_url,
        }),
    )
        .into_response();
    if let Some(value) = cookie_header {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    Ok(response)
}

struct Callback {
    state: ProtocolSecret,
    code: Option<ProtocolSecret>,
}
fn callback_query(raw: Option<String>) -> Result<Callback, ()> {
    let raw = Zeroizing::new(raw.ok_or(())?);
    if raw.len() > 4096 {
        return Err(());
    }
    let mut values = std::collections::BTreeMap::<String, Zeroizing<String>>::new();
    for (key, value) in url::form_urlencoded::parse(raw.as_bytes()) {
        if !matches!(
            key.as_ref(),
            "state" | "code" | "iss" | "error" | "error_description" | "error_uri"
        ) || values
            .insert(key.into_owned(), Zeroizing::new(value.into_owned()))
            .is_some()
        {
            return Err(());
        }
    }
    let state = values.remove("state").ok_or(())?;
    crate::auth::decode_cookie_secret(&state).map_err(|_| ())?;
    let code = values.remove("code");
    let denied = values.contains_key("error");
    if values
        .get("iss")
        .is_some_and(|issuer| issuer.as_str() != GITHUB_OAUTH_ISSUER)
        || code.is_some() == denied
        || code.as_ref().is_some_and(|s| {
            s.is_empty() || s.len() > 512 || !s.bytes().all(|b| (33..=126).contains(&b))
        })
    {
        return Err(());
    }
    Ok(Callback {
        state: ProtocolSecret::new(state.as_bytes().to_vec()),
        code: code.map(|s| ProtocolSecret::new(s.as_bytes().to_vec())),
    })
}
fn browser_proof(
    headers: &HeaderMap,
    secure: bool,
) -> Result<(BrowserProof, Zeroizing<String>), ()> {
    let name = if secure { SECURE_COOKIE } else { COOKIE };
    let mut value = None;
    let mut bytes = 0;
    let mut pairs = 0;
    for header in headers.get_all(header::COOKIE) {
        bytes += header.as_bytes().len();
        if bytes > 8192 {
            return Err(());
        }
        for pair in header.to_str().map_err(|_| ())?.split(';') {
            pairs += 1;
            if pairs > 64 {
                return Err(());
            }
            let (key, current) = pair.trim().split_once('=').ok_or(())?;
            if key == name && value.replace(Zeroizing::new(current.to_owned())).is_some() {
                return Err(());
            }
        }
    }
    let value = value.ok_or(())?;
    if value.len() > MAX_COOKIE {
        return Err(());
    }
    let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(&*value).map_err(|_| ())?);
    if URL_SAFE_NO_PAD.encode(&*bytes) != *value {
        return Err(());
    }
    let proof: BrowserProof = serde_json::from_slice(&bytes).map_err(|_| ())?;
    if !matches!(proof.v, 1 | 2)
        || (proof.v == 2 && proof.connection_id.as_uuid() != proof.operation_id.as_uuid())
        || crate::auth::decode_cookie_secret(&proof.browser_binding).is_err()
    {
        return Err(());
    }
    Ok((proof, value))
}

#[utoipa::path(get,path="/api/v1/connections/github/callback",operation_id="git_installation_callback",tag="github-connections",responses((status=303,description="Clean UI completion URL; provider codes and state are never forwarded")))]
/// Always consumes the browser protocol cookie and returns a clean fixed-origin URL.
pub async fn callback(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(metadata): Extension<RequestMetadata>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let destination = callback_inner(&state, id, metadata, &headers, raw)
        .await
        .ok();
    completion_redirect(&state, destination.as_ref())
}
async fn callback_inner(
    state: &AuthState,
    id: CorrelationId,
    metadata: RequestMetadata,
    headers: &HeaderMap,
    raw: Option<String>,
) -> Result<BrowserProof, ()> {
    state
        .rate_limiter
        .check(&metadata.client_ip.to_string(), "callback")
        .await
        .map_err(|_| ())?;
    let query = callback_query(raw)?;
    let (proof, encoded) = browser_proof(headers, state.session_cookie_secure)?;
    let browser = AuthenticatedBrowser(authenticate_headers(state, headers).await.map_err(|_| ())?);
    let mode = if proof.administrative_reason.is_some() {
        AccessPath::Administrator
    } else {
        AccessPath::Owner
    };
    let mut authority_headers = HeaderMap::new();
    if let Some(reason) = &proof.administrative_reason {
        authority_headers.insert(
            super::super::conditional::ADMIN_REASON.clone(),
            reason.parse().map_err(|_| ())?,
        );
    }
    let auth = authority(
        state,
        &browser,
        id,
        proof.organization_id,
        mode,
        &authority_headers,
    )
    .await
    .map_err(|_| ())?;
    if proof.v == 2 {
        discovery::claim(state, auth, &proof, encoded.as_str(), query).await?;
        return Ok(proof);
    }
    let service = service(state, id).map_err(|_| ())?;
    let hashes = GitProtocolHashes {
        state: hash_secret(b"github-app-state-v1", query.state.expose()),
        browser_binding: hash_secret(b"github-app-browser-v1", encoded.as_bytes()),
    };
    let claim = service
        .repository
        .claim_authorization(
            auth.clone(),
            proof.connection_id,
            proof.operation_id,
            hashes,
        )
        .await
        .map_err(|_| ())?;
    if let Some(code) = query.code {
        tokio::spawn(async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(75),
                service.finish_claimed_authorization(auth, claim, code),
            )
            .await;
        });
    } else {
        service
            .repository
            .finish_authorization(
                auth,
                claim.lease,
                GitAuthorizationOutcome::Failed(GitHealthCode::Denied),
            )
            .await
            .map_err(|_| ())?;
    }
    Ok(proof)
}
fn completion_redirect(state: &AuthState, proof: Option<&BrowserProof>) -> Response {
    let mut location = format!("{}/connections/github/complete", state.ui_origin);
    if let Some(proof) = proof.filter(|proof| proof.v == 2) {
        location = format!(
            "{}{}/{}/connections/github?discovery={}",
            state.ui_origin,
            if proof.administrative_reason.is_some() {
                "/admin/organizations"
            } else {
                "/organizations"
            },
            proof.organization_id,
            proof.operation_id,
        );
    } else if let Some(proof) = proof {
        let _ = write!(
            location,
            "?organization_id={}&connection_id={}&operation_id={}&administrative={}",
            proof.organization_id,
            proof.connection_id,
            proof.operation_id,
            proof.administrative_reason.is_some()
        );
    }
    let mut response = match HeaderValue::from_str(&location) {
        Ok(location) => (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if let Ok(value) = cookie(state, "", 0) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}
pub(crate) fn context_failure_response(state: &AuthState) -> Response {
    completion_redirect(state, None)
}

#[cfg(test)]
mod tests {
    use super::{
        BrowserProof, COOKIE, ConnectionOperationId, HeaderMap, OrganizationId,
        ProviderConnectionId, browser_proof, callback_query, encode, header,
    };

    #[test]
    fn authorization_callback_validates_github_issuer() {
        let state = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA";
        let base = format!("state={state}&code=synthetic-code");
        let issuer = "https%3A%2F%2Fgithub.com%2Flogin%2Foauth";

        let callback = callback_query(Some(format!("{base}&iss={issuer}"))).unwrap();
        assert_eq!(callback.state.expose(), state.as_bytes());
        assert_eq!(callback.code.unwrap().expose(), b"synthetic-code");
        assert!(callback_query(Some(base.clone())).is_ok());

        for invalid in [
            format!("{base}&iss="),
            format!("{base}&iss=https%3A%2F%2Fexample.invalid"),
            format!("{base}&iss={issuer}&iss={issuer}"),
        ] {
            assert!(callback_query(Some(invalid)).is_err());
        }
    }

    #[test]
    fn discovery_browser_proof_must_bind_the_same_attempt() {
        let operation_id = ConnectionOperationId::generate();
        let mut proof = BrowserProof {
            v: 1,
            organization_id: OrganizationId::generate(),
            connection_id: ProviderConnectionId::generate(),
            operation_id,
            browser_binding: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA".into(),
            administrative_reason: None,
        };
        let cookie = |proof: &BrowserProof| {
            let encoded = encode(proof).unwrap();
            let mut headers = HeaderMap::new();
            headers.insert(
                header::COOKIE,
                format!("{COOKIE}={}", encoded.as_str()).parse().unwrap(),
            );
            headers
        };

        assert!(browser_proof(&cookie(&proof), false).is_ok());
        proof.v = 2;
        assert!(browser_proof(&cookie(&proof), false).is_err());
        proof.connection_id = ProviderConnectionId::from_uuid(operation_id.as_uuid()).unwrap();
        assert!(browser_proof(&cookie(&proof), false).is_ok());
        proof.v = 3;
        assert!(browser_proof(&cookie(&proof), false).is_err());
    }
}
