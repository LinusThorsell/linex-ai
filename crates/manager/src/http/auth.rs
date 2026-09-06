//! Browser-bound GitHub OAuth HTTP transport.

use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{RawQuery, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use linex_application::{
    AuthFailure, AuthenticatedIdentity, OAuthAttemptClaim, OAuthAttemptCreate,
    OAuthCompletionOutcome, OAuthFailureFinalization, OAuthLoginFinalization, ProtocolSecret,
};
use linex_domain::{CorrelationId, ErrorCode, OAuthAttemptId, SessionId, VerifiedEmailStatus};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::{AuthState, decode_cookie_secret, encode_secret, hash_secret, pkce_challenge};

use super::{error::ApiError, request_context::RequestMetadata};

const OAUTH_COOKIE: &str = "linex_oauth";
const OAUTH_COOKIE_PRODUCTION: &str = "__Host-linex_oauth";
const COMPLETION_COOKIE: &str = "linex_oauth_completion";
const COMPLETION_COOKIE_PRODUCTION: &str = "__Host-linex_oauth_completion";
const COMPLETION_HEADER: &str = "x-linex-auth-completion";

#[derive(Deserialize, ToSchema)]
pub struct CreateGitHubAuthorizationRequest {}

#[derive(Serialize, ToSchema)]
pub struct CreateGitHubAuthorizationResponse {
    authorization_url: String,
    #[schema(value_type = String, format = "date-time")]
    expires_at: linex_domain::UtcTimestamp,
}

#[derive(Serialize, ToSchema)]
pub struct LoginCompletionResponse {
    status: LoginCompletionStatus,
    next_path: &'static str,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoginCompletionStatus {
    Authenticated,
}

#[derive(Serialize, ToSchema)]
pub struct CurrentUserResponse {
    #[schema(value_type = String, format = "uuid")]
    id: linex_domain::UserId,
    github_login: String,
    display_name: Option<String>,
    verified_email_status: VerifiedEmailStatusDto,
    invitation_eligible: bool,
    organization_access: OrganizationAccessDto,
    platform_administrator: bool,
}

#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerifiedEmailStatusDto {
    Available,
    Missing,
}

#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationAccessDto {
    None,
}

/// Create a short-lived browser-bound GitHub OAuth authorization.
///
/// # Errors
///
/// Returns a value-free [`ApiError`] when origin validation, rate limiting,
/// randomness, persistence, or provider URL construction fails.
#[utoipa::path(
    post,
    path = "/api/v1/auth/github/authorizations",
    tag = "authentication",
    request_body = CreateGitHubAuthorizationRequest,
    responses(
        (status = 201, description = "OAuth authorization created", body = CreateGitHubAuthorizationResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 400, description = "Invalid browser protocol", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 429, description = "Pre-authentication rate limit", body = super::error::ApiErrorEnvelope,
            headers(
                ("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"),
                ("Retry-After" = u32, description = "Seconds until another attempt can be made")
            )),
        (status = 500, description = "Safe internal failure", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier")))
    )
)]
pub async fn create_authorization(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(metadata): Extension<RequestMetadata>,
    headers: HeaderMap,
    Json(_request): Json<CreateGitHubAuthorizationRequest>,
) -> Result<Response, ApiError> {
    verify_ui_origin(&headers, &state).map_err(|failure| api_error(failure, request_id))?;
    state
        .rate_limiter
        .check(&metadata.client_ip.to_string(), "start")
        .await
        .map_err(|failure| api_error(failure, request_id))?;

    let state_value = encode_secret(
        &state
            .random
            .bytes(32)
            .map_err(|failure| api_error(failure, request_id))?,
    );
    let browser_value = state
        .random
        .bytes(32)
        .map_err(|failure| api_error(failure, request_id))?;
    let browser_hash = hash_secret(b"oauth-browser-binding", browser_value.expose());
    let browser_cookie = encode_secret(&browser_value);
    let verifier = encode_secret(
        &state
            .random
            .bytes(32)
            .map_err(|failure| api_error(failure, request_id))?,
    );
    let challenge = pkce_challenge(&verifier);
    let attempt = OAuthAttemptCreate {
        id: OAuthAttemptId::generate(),
        state_hash: hash_secret(b"oauth-state", state_value.expose()),
        browser_binding_hash: browser_hash,
        pkce_verifier: verifier,
    };
    let expires_at = state
        .attempts
        .create(attempt)
        .await
        .map_err(|failure| api_error(failure, request_id))?;
    let authorization_url = state
        .provider
        .authorization_url(&state_value, &challenge, &state.callback_url)
        .map_err(|failure| api_error(failure, request_id))?;
    let cookie_value = browser_cookie
        .expose_text()
        .map_err(|failure| api_error(failure, request_id))?;
    let mut response = (
        StatusCode::CREATED,
        Json(CreateGitHubAuthorizationResponse {
            authorization_url,
            expires_at,
        }),
    )
        .into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        protocol_cookie(
            oauth_cookie_name(state.session_cookie_secure),
            cookie_value,
            600,
            state.session_cookie_secure,
        ),
    );
    add_oauth_headers(&mut response);
    Ok(response)
}

#[derive(Default)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    denied: bool,
}

fn parse_callback_query(raw: Option<String>) -> Result<CallbackQuery, AuthFailure> {
    let raw = raw.ok_or(AuthFailure::InvalidFlow)?;
    if raw.len() > 4 * 1024 {
        return Err(AuthFailure::InvalidFlow);
    }
    let mut values = BTreeMap::<String, String>::new();
    for (name, value) in url::form_urlencoded::parse(raw.as_bytes()) {
        if !matches!(
            name.as_ref(),
            "code" | "state" | "error" | "error_description" | "error_uri"
        ) || values
            .insert(name.into_owned(), value.into_owned())
            .is_some()
        {
            return Err(AuthFailure::InvalidFlow);
        }
    }
    let code = values.remove("code");
    let state = values.remove("state");
    let denied = values.contains_key("error");
    if code.is_some() == denied
        || state.as_ref().is_none_or(|value| {
            value.len() != 43
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        || code
            .as_ref()
            .is_some_and(|value| value.is_empty() || value.len() > 512 || !value.is_ascii())
    {
        return Err(AuthFailure::InvalidFlow);
    }
    Ok(CallbackQuery {
        code,
        state,
        denied,
    })
}

/// Consume a GitHub callback once and redirect to a fixed clean UI URL.
#[utoipa::path(
    get,
    path = "/api/v1/auth/github/callback",
    tag = "authentication",
    responses(
        (status = 303, description = "Fixed clean UI completion redirect",
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier")))
    )
)]
pub async fn callback(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(metadata): Extension<RequestMetadata>,
    headers: HeaderMap,
    RawQuery(raw_query): RawQuery,
) -> Response {
    let result = callback_inner(&state, request_id, metadata, &headers, raw_query).await;
    let mut response = match result {
        Ok(response) => response,
        Err(failure) => {
            tracing::warn!(
                target: "linex_manager",
                request_id = %request_id,
                failure_category = callback_failure_category(failure),
                "OAuth callback could not persist its browser completion"
            );
            return callback_context_failure_response(&state);
        }
    };
    clear_cookie(
        &mut response,
        oauth_cookie_name(state.session_cookie_secure),
        state.session_cookie_secure,
    );
    add_oauth_headers(&mut response);
    response
}

pub(crate) fn callback_context_failure_response(state: &AuthState) -> Response {
    let mut response = clean_completion_redirect(state);
    clear_cookie(
        &mut response,
        oauth_cookie_name(state.session_cookie_secure),
        state.session_cookie_secure,
    );
    clear_cookie(
        &mut response,
        completion_cookie_name(state.session_cookie_secure),
        state.session_cookie_secure,
    );
    add_oauth_headers(&mut response);
    response
}

async fn callback_inner(
    state: &AuthState,
    request_id: CorrelationId,
    metadata: RequestMetadata,
    headers: &HeaderMap,
    raw_query: Option<String>,
) -> Result<Response, AuthFailure> {
    match state
        .rate_limiter
        .check(&metadata.client_ip.to_string(), "callback")
        .await
    {
        Ok(()) => {}
        Err(AuthFailure::RateLimited(retry_after)) => {
            return completion_redirect(
                state,
                request_id,
                OAuthCompletionOutcome::RateLimited(retry_after),
            )
            .await;
        }
        Err(failure) => return Err(failure),
    }
    let Ok((query, claim)) = claim_callback_attempt(state, headers, raw_query).await else {
        return completion_redirect(state, request_id, OAuthCompletionOutcome::InvalidFlow).await;
    };
    if query.denied {
        return finalize_failure_redirect(
            state,
            request_id,
            claim.id,
            OAuthCompletionOutcome::ProviderDenied,
        )
        .await;
    }
    let attempt_id = claim.id;
    let identity = match discover_and_resolve(state, query, claim).await {
        Ok(identity) => identity,
        Err(failure) => {
            let outcome = completion_outcome(failure);
            return finalize_failure_redirect(state, request_id, attempt_id, outcome).await;
        }
    };

    let session_raw = state.random.bytes(32)?;
    let completion_raw = state.random.bytes(32)?;
    let session_hash = hash_secret(b"human-session", session_raw.expose());
    let previous_hash = cookie_value(headers, &state.session_cookie_name)
        .and_then(|value| decode_cookie_secret(&value))
        .ok()
        .map(|value| hash_secret(b"human-session", value.expose()));
    state
        .callback_finalizer
        .finalize_login(OAuthLoginFinalization {
            attempt_id,
            user_id: identity.user_id,
            session_id: SessionId::generate(),
            session_verifier_hash: session_hash,
            previous_session_verifier_hash: previous_hash,
            completion_verifier_hash: hash_secret(b"oauth-completion", completion_raw.expose()),
            request_id,
        })
        .await?;
    Ok(completion_response(
        state,
        &completion_raw,
        Some(&session_raw),
    ))
}

async fn claim_callback_attempt(
    state: &AuthState,
    headers: &HeaderMap,
    raw_query: Option<String>,
) -> Result<(CallbackQuery, OAuthAttemptClaim), AuthFailure> {
    let query = parse_callback_query(raw_query)?;
    let binding = cookie_value(headers, oauth_cookie_name(state.session_cookie_secure))
        .and_then(|value| decode_cookie_secret(&value))?;
    let state_value = ProtocolSecret::new(
        query
            .state
            .as_ref()
            .ok_or(AuthFailure::InvalidFlow)?
            .clone()
            .into_bytes(),
    );
    let claim = state
        .attempts
        .claim(
            hash_secret(b"oauth-state", state_value.expose()),
            hash_secret(b"oauth-browser-binding", binding.expose()),
        )
        .await?;
    Ok((query, claim))
}

async fn discover_and_resolve(
    state: &AuthState,
    query: CallbackQuery,
    claim: OAuthAttemptClaim,
) -> Result<AuthenticatedIdentity, AuthFailure> {
    let provider_identity = state
        .provider
        .discover(
            ProtocolSecret::new(query.code.ok_or(AuthFailure::InvalidFlow)?.into_bytes()),
            claim.pkce_verifier,
            &state.callback_url,
        )
        .await?;
    state
        .identities
        .resolve_and_refresh(provider_identity)
        .await
}

async fn completion_redirect(
    state: &AuthState,
    request_id: CorrelationId,
    outcome: OAuthCompletionOutcome,
) -> Result<Response, AuthFailure> {
    let completion_raw = state.random.bytes(32)?;
    state
        .completions
        .create(
            hash_secret(b"oauth-completion", completion_raw.expose()),
            outcome,
            request_id,
        )
        .await?;
    Ok(completion_response(state, &completion_raw, None))
}

async fn finalize_failure_redirect(
    state: &AuthState,
    request_id: CorrelationId,
    attempt_id: OAuthAttemptId,
    outcome: OAuthCompletionOutcome,
) -> Result<Response, AuthFailure> {
    let completion_raw = state.random.bytes(32)?;
    state
        .callback_finalizer
        .finalize_failure(OAuthFailureFinalization {
            attempt_id,
            outcome,
            completion_verifier_hash: hash_secret(b"oauth-completion", completion_raw.expose()),
            request_id,
        })
        .await?;
    Ok(completion_response(state, &completion_raw, None))
}

fn completion_response(
    state: &AuthState,
    completion_raw: &ProtocolSecret,
    session_raw: Option<&ProtocolSecret>,
) -> Response {
    let completion_cookie = encode_secret(completion_raw);
    let mut response = (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, state.ui_completion_url.as_str())],
    )
        .into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        protocol_cookie(
            completion_cookie_name(state.session_cookie_secure),
            completion_cookie
                .expose_text()
                .expect("base64url completion secret is UTF-8"),
            300,
            state.session_cookie_secure,
        ),
    );
    if let Some(session_raw) = session_raw {
        let session_cookie = encode_secret(session_raw);
        response.headers_mut().append(
            header::SET_COOKIE,
            protocol_cookie(
                &state.session_cookie_name,
                session_cookie
                    .expose_text()
                    .expect("base64url session secret is UTF-8"),
                state.session_cookie_max_age,
                state.session_cookie_secure,
            ),
        );
    }
    response
}

fn clean_completion_redirect(state: &AuthState) -> Response {
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, state.ui_completion_url.as_str())],
    )
        .into_response()
}

/// Consume the safe result shuttle; it cannot authenticate this operation.
#[utoipa::path(
    post,
    path = "/api/v1/auth/github/completion",
    tag = "authentication",
    responses(
        (status = 200, description = "Authentication completed", body = LoginCompletionResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 400, description = "Invalid or consumed completion", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 401, description = "GitHub sign-in denied or session unavailable", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 403, description = "Granted OAuth scopes invalid", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 429, description = "Pre-authentication rate limit", body = super::error::ApiErrorEnvelope,
            headers(
                ("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"),
                ("Retry-After" = u32, description = "Seconds until another attempt can be made")
            )),
        (status = 502, description = "Provider unavailable", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 500, description = "Safe internal failure", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier")))
    )
)]
pub async fn consume_completion(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    headers: HeaderMap,
) -> Response {
    let result = consume_completion_inner(&state, &headers).await;
    let mut response = match result {
        Ok(response) => response,
        Err(failure) => api_error(failure, request_id).into_response(),
    };
    clear_cookie(
        &mut response,
        completion_cookie_name(state.session_cookie_secure),
        state.session_cookie_secure,
    );
    add_oauth_headers(&mut response);
    response
}

async fn consume_completion_inner(
    state: &AuthState,
    headers: &HeaderMap,
) -> Result<Response, AuthFailure> {
    verify_ui_origin(headers, state)?;
    if headers
        .get(COMPLETION_HEADER)
        .and_then(|value| value.to_str().ok())
        != Some("1")
    {
        return Err(AuthFailure::InvalidFlow);
    }
    let completion = cookie_value(headers, completion_cookie_name(state.session_cookie_secure))
        .and_then(|value| decode_cookie_secret(&value))?;
    let completion = state
        .completions
        .consume(hash_secret(b"oauth-completion", completion.expose()))
        .await?;
    match completion.outcome {
        OAuthCompletionOutcome::Authenticated => {
            authenticate_session(state, headers).await?;
            Ok(Json(LoginCompletionResponse {
                status: LoginCompletionStatus::Authenticated,
                next_path: "/no-access",
            })
            .into_response())
        }
        OAuthCompletionOutcome::InvalidFlow => Err(AuthFailure::InvalidFlow),
        OAuthCompletionOutcome::ProviderDenied => Err(AuthFailure::ProviderDenied),
        OAuthCompletionOutcome::EmailVerificationRequired => {
            Err(AuthFailure::EmailVerificationRequired)
        }
        OAuthCompletionOutcome::InvalidScope => Err(AuthFailure::InvalidScope),
        OAuthCompletionOutcome::ProviderUnavailable => Err(AuthFailure::ProviderUnavailable),
        OAuthCompletionOutcome::RateLimited(retry_after) => {
            Err(AuthFailure::RateLimited(retry_after))
        }
    }
}

/// Return the authenticated no-organization-access projection.
///
/// # Errors
///
/// Returns a safe [`ApiError`] when the session is missing/invalid or the
/// identity projection cannot be loaded.
#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "authentication",
    responses(
        (status = 200, description = "Authenticated self projection", body = CurrentUserResponse,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 401, description = "No valid session", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier"))),
        (status = 500, description = "Safe internal failure", body = super::error::ApiErrorEnvelope,
            headers(("X-Request-ID" = String, description = "Authoritative UUIDv7 request correlation identifier")))
    )
)]
pub async fn me(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session = authenticate_session(&state, &headers)
        .await
        .map_err(|_| ApiError::new(ErrorCode::AuthenticationRequired, request_id))?;
    let identity = state
        .identities
        .get(session.user_id)
        .await
        .map_err(|failure| api_error(failure, request_id))?;
    let invitation_eligible = identity.verified_email_status == VerifiedEmailStatus::Available;
    Ok(Json(CurrentUserResponse {
        id: identity.user_id,
        github_login: identity.login,
        display_name: identity.display_name,
        verified_email_status: match identity.verified_email_status {
            VerifiedEmailStatus::Available => VerifiedEmailStatusDto::Available,
            VerifiedEmailStatus::Missing => VerifiedEmailStatusDto::Missing,
        },
        invitation_eligible,
        organization_access: OrganizationAccessDto::None,
        platform_administrator: state
            .platform_admin_github_ids
            .contains(&identity.github_user_id.get()),
    })
    .into_response())
}

async fn authenticate_session(
    state: &AuthState,
    headers: &HeaderMap,
) -> Result<linex_application::SessionRecord, AuthFailure> {
    let value = cookie_value(headers, &state.session_cookie_name)
        .and_then(|value| decode_cookie_secret(&value))?;
    state
        .sessions
        .authenticate(hash_secret(b"human-session", value.expose()))
        .await
}

fn verify_ui_origin(headers: &HeaderMap, state: &AuthState) -> Result<(), AuthFailure> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .ok_or(AuthFailure::InvalidFlow)?;
    if origin != state.ui_origin {
        return Err(AuthFailure::InvalidFlow);
    }
    Ok(())
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Result<String, AuthFailure> {
    let mut found = None;
    for raw in headers.get_all(header::COOKIE) {
        let raw = raw.to_str().map_err(|_| AuthFailure::InvalidFlow)?;
        for pair in raw.split(';') {
            let (candidate, value) = pair
                .trim()
                .split_once('=')
                .ok_or(AuthFailure::InvalidFlow)?;
            if candidate == name && found.replace(value.to_owned()).is_some() {
                return Err(AuthFailure::InvalidFlow);
            }
        }
    }
    found.ok_or(AuthFailure::InvalidFlow)
}

fn protocol_cookie(name: &str, value: &str, max_age: u64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
    ))
    .expect("validated cookie names and base64url values form a header")
}

fn clear_cookie(response: &mut Response, name: &str, secure: bool) {
    response
        .headers_mut()
        .append(header::SET_COOKIE, protocol_cookie(name, "", 0, secure));
}

const fn oauth_cookie_name(secure: bool) -> &'static str {
    if secure {
        OAUTH_COOKIE_PRODUCTION
    } else {
        OAUTH_COOKIE
    }
}

const fn completion_cookie_name(secure: bool) -> &'static str {
    if secure {
        COMPLETION_COOKIE_PRODUCTION
    } else {
        COMPLETION_COOKIE
    }
}

fn add_oauth_headers(response: &mut Response) {
    response
        .headers_mut()
        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
}

const fn completion_outcome(failure: AuthFailure) -> OAuthCompletionOutcome {
    match failure {
        AuthFailure::InvalidFlow => OAuthCompletionOutcome::InvalidFlow,
        AuthFailure::ProviderDenied => OAuthCompletionOutcome::ProviderDenied,
        AuthFailure::EmailVerificationRequired => OAuthCompletionOutcome::EmailVerificationRequired,
        AuthFailure::InvalidScope => OAuthCompletionOutcome::InvalidScope,
        AuthFailure::InvalidProviderResponse
        | AuthFailure::ProviderUnavailable
        | AuthFailure::PersistenceUnavailable
        | AuthFailure::Internal => OAuthCompletionOutcome::ProviderUnavailable,
        AuthFailure::RateLimited(retry_after) => OAuthCompletionOutcome::RateLimited(retry_after),
    }
}

const fn api_error(failure: AuthFailure, request_id: CorrelationId) -> ApiError {
    let code = match failure {
        AuthFailure::InvalidFlow => ErrorCode::OAuthFlowInvalid,
        AuthFailure::ProviderDenied => ErrorCode::OAuthProviderDenied,
        AuthFailure::EmailVerificationRequired => ErrorCode::OAuthEmailVerificationRequired,
        AuthFailure::InvalidScope => ErrorCode::OAuthScopeInvalid,
        AuthFailure::InvalidProviderResponse | AuthFailure::ProviderUnavailable => {
            ErrorCode::OAuthProviderUnavailable
        }
        AuthFailure::RateLimited(retry_after) => {
            return ApiError::with_retry_after(
                ErrorCode::RateLimited,
                request_id,
                retry_after.get(),
            );
        }
        AuthFailure::PersistenceUnavailable | AuthFailure::Internal => ErrorCode::InternalError,
    };
    ApiError::new(code, request_id)
}

const fn callback_failure_category(failure: AuthFailure) -> &'static str {
    match failure {
        AuthFailure::InvalidFlow => "invalid_flow",
        AuthFailure::ProviderDenied => "provider_denied",
        AuthFailure::EmailVerificationRequired => "email_verification_required",
        AuthFailure::InvalidScope => "invalid_scope",
        AuthFailure::InvalidProviderResponse => "invalid_provider_response",
        AuthFailure::ProviderUnavailable => "provider_unavailable",
        AuthFailure::RateLimited(_) => "rate_limited",
        AuthFailure::PersistenceUnavailable => "persistence_unavailable",
        AuthFailure::Internal => "internal",
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};
    use linex_application::{
        AuthFailure, OAuthCompletionOutcome, ProtocolSecret, RetryAfterSeconds,
    };

    use super::{
        completion_outcome, cookie_value, parse_callback_query, pkce_challenge, protocol_cookie,
    };

    const STATE: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

    #[test]
    fn callback_query_is_closed_bounded_and_provider_error_text_is_discarded() {
        for query in [
            None,
            Some(String::new()),
            Some(format!("code=a&state={STATE}&state={STATE}")),
            Some(format!("code=a&state={STATE}&unexpected=value")),
            Some(format!("code=a&error=denied&state={STATE}")),
            Some("code=a&state=short".to_owned()),
            Some(format!("code={}&state={STATE}", "a".repeat(513))),
            Some(format!(
                "code=a&state={STATE}&error_description={}",
                "x".repeat(4097)
            )),
        ] {
            assert!(parse_callback_query(query).is_err());
        }

        let denial = parse_callback_query(Some(format!(
            "error=access_denied&error_description=provider-controlled&error_uri=https%3A%2F%2Fevil.invalid&state={STATE}"
        )))
        .unwrap();
        assert!(denial.denied);
        assert!(denial.code.is_none());
    }

    #[test]
    fn cookie_parser_rejects_missing_malformed_and_ambiguous_bindings() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            cookie_value(&headers, "linex_oauth"),
            Err(AuthFailure::InvalidFlow)
        );
        headers.insert(header::COOKIE, HeaderValue::from_static("malformed"));
        assert_eq!(
            cookie_value(&headers, "linex_oauth"),
            Err(AuthFailure::InvalidFlow)
        );
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("linex_oauth=one; linex_oauth=two"),
        );
        assert_eq!(
            cookie_value(&headers, "linex_oauth"),
            Err(AuthFailure::InvalidFlow)
        );
    }

    #[test]
    fn pkce_is_rfc7636_s256_and_protocol_cookies_are_host_only() {
        let verifier = ProtocolSecret::new(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_vec());
        assert_eq!(
            pkce_challenge(&verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let cookie = protocol_cookie("__Host-linex_oauth", "value", 600, true);
        let rendered = cookie.to_str().unwrap();
        assert!(rendered.contains("Path=/"));
        assert!(rendered.contains("Max-Age=600"));
        assert!(rendered.contains("HttpOnly"));
        assert!(rendered.contains("SameSite=Lax"));
        assert!(rendered.contains("Secure"));
        assert!(!rendered.contains("Domain="));
    }

    #[test]
    fn all_failures_map_to_safe_closed_completion_categories() {
        assert_eq!(
            completion_outcome(AuthFailure::InvalidFlow),
            OAuthCompletionOutcome::InvalidFlow
        );
        assert_eq!(
            completion_outcome(AuthFailure::ProviderDenied),
            OAuthCompletionOutcome::ProviderDenied
        );
        assert_eq!(
            completion_outcome(AuthFailure::InvalidScope),
            OAuthCompletionOutcome::InvalidScope
        );
        assert_eq!(
            completion_outcome(AuthFailure::RateLimited(
                RetryAfterSeconds::new(17).unwrap()
            )),
            OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(17).unwrap())
        );
        assert_eq!(
            completion_outcome(AuthFailure::EmailVerificationRequired),
            OAuthCompletionOutcome::EmailVerificationRequired
        );
        for failure in [
            AuthFailure::InvalidProviderResponse,
            AuthFailure::ProviderUnavailable,
            AuthFailure::PersistenceUnavailable,
            AuthFailure::Internal,
        ] {
            assert_eq!(
                completion_outcome(failure),
                OAuthCompletionOutcome::ProviderUnavailable
            );
        }
    }
}
