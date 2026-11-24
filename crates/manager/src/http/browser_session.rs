//! Reusable authenticated-browser request boundary.

use axum::{
    Extension,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, header},
    middleware::Next,
    response::{IntoResponse as _, Response},
};
use linex_application::{AuthenticatedSession, SessionFailure, SessionVerifierHash};
use linex_domain::{CorrelationId, ErrorCode};

use crate::auth::{AuthState, decode_cookie_secret, hash_secret};

use super::{browser_security, error::ApiError};

const MAX_COOKIE_HEADER_BYTES: usize = 8 * 1024;
const MAX_COOKIE_PAIRS: usize = 64;

#[derive(Clone)]
pub struct AuthenticatedBrowser(pub AuthenticatedSession);

impl std::fmt::Debug for AuthenticatedBrowser {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthenticatedBrowser")
            .field("user_id", &self.0.user_id)
            .field("renewed", &self.0.renewed)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BrowserAuthenticationFailure {
    Missing,
    Malformed,
    Session(SessionFailure),
}

pub(crate) async fn authenticate_headers(
    state: &AuthState,
    headers: &HeaderMap,
) -> Result<AuthenticatedSession, BrowserAuthenticationFailure> {
    let verifier = session_verifier(state, headers)?;
    state
        .sessions
        .authenticate_and_renew(verifier)
        .await
        .map_err(BrowserAuthenticationFailure::Session)
}

pub(crate) fn session_verifier(
    state: &AuthState,
    headers: &HeaderMap,
) -> Result<SessionVerifierHash, BrowserAuthenticationFailure> {
    let value = canonical_session_cookie(headers, &state.session_cookie_name)?;
    let raw = decode_cookie_secret(value).map_err(|_| BrowserAuthenticationFailure::Malformed)?;
    Ok(SessionVerifierHash::new(hash_secret(
        b"human-session",
        raw.expose(),
    )))
}

pub async fn middleware(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    mut request: Request,
    next: Next,
) -> Response {
    let authentication = authenticate_headers(&state, request.headers()).await;
    let session = match authentication {
        Ok(session) => session,
        Err(failure) => return authentication_failure_response(&state, request_id, failure),
    };
    if browser_security::validate_csrf(request.method(), request.headers(), &state, &session)
        .is_err()
    {
        tracing::warn!(
            target: "linex_manager",
            request_id = %request_id,
            failure_category = "csrf_validation_failed",
            "browser_request_rejected"
        );
        return ApiError::new(ErrorCode::CsrfValidationFailed, request_id).into_response();
    }
    tracing::info!(
        target: "linex_manager",
        request_id = %request_id,
        user_id = %session.user_id,
        renewed = session.renewed,
        "browser_session_authenticated"
    );
    request
        .extensions_mut()
        .insert(AuthenticatedBrowser(session));
    next.run(request).await
}

fn authentication_failure_response(
    state: &AuthState,
    request_id: CorrelationId,
    failure: BrowserAuthenticationFailure,
) -> Response {
    let (code, clear_cookie, category) = match failure {
        BrowserAuthenticationFailure::Missing => {
            (ErrorCode::AuthenticationRequired, false, "missing")
        }
        BrowserAuthenticationFailure::Malformed => {
            (ErrorCode::AuthenticationRequired, true, "malformed")
        }
        BrowserAuthenticationFailure::Session(SessionFailure::Invalid) => {
            (ErrorCode::AuthenticationRequired, true, "invalid")
        }
        BrowserAuthenticationFailure::Session(SessionFailure::Unavailable) => (
            ErrorCode::ServiceUnavailable,
            false,
            "persistence_unavailable",
        ),
        BrowserAuthenticationFailure::Session(SessionFailure::Internal) => {
            (ErrorCode::InternalError, false, "internal")
        }
    };
    tracing::warn!(
        target: "linex_manager",
        request_id = %request_id,
        failure_category = category,
        "browser_session_authentication_failed"
    );
    let mut response = ApiError::new(code, request_id).into_response();
    if clear_cookie {
        append_clear_session_cookie(&mut response, state);
    }
    response
}

fn canonical_session_cookie<'a>(
    headers: &'a HeaderMap,
    name: &str,
) -> Result<&'a str, BrowserAuthenticationFailure> {
    let mut bytes = 0_usize;
    let mut pairs = 0_usize;
    let mut found = None;
    for raw in headers.get_all(header::COOKIE) {
        bytes = bytes
            .checked_add(raw.as_bytes().len())
            .ok_or(BrowserAuthenticationFailure::Malformed)?;
        if bytes > MAX_COOKIE_HEADER_BYTES {
            return Err(BrowserAuthenticationFailure::Malformed);
        }
        let raw = raw
            .to_str()
            .map_err(|_| BrowserAuthenticationFailure::Malformed)?;
        for pair in raw.split(';') {
            pairs += 1;
            if pairs > MAX_COOKIE_PAIRS {
                return Err(BrowserAuthenticationFailure::Malformed);
            }
            let (candidate, value) = pair
                .trim()
                .split_once('=')
                .ok_or(BrowserAuthenticationFailure::Malformed)?;
            if candidate.is_empty() {
                return Err(BrowserAuthenticationFailure::Malformed);
            }
            if candidate == name && found.replace(value).is_some() {
                return Err(BrowserAuthenticationFailure::Malformed);
            }
        }
    }
    found.ok_or(BrowserAuthenticationFailure::Missing)
}

#[must_use]
pub(crate) fn session_cookie(name: &str, value: &str, max_age: u64, secure: bool) -> HeaderValue {
    cookie(name, value, max_age, secure, false)
}

pub(crate) fn append_clear_session_cookie(response: &mut Response, state: &AuthState) {
    response.headers_mut().append(
        header::SET_COOKIE,
        cookie(
            &state.session_cookie_name,
            "",
            0,
            state.session_cookie_secure,
            true,
        ),
    );
}

fn cookie(name: &str, value: &str, max_age: u64, secure: bool, expired: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    let expires_attribute = if expired {
        "; Expires=Thu, 01 Jan 1970 00:00:00 GMT"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={max_age}{expires_attribute}; HttpOnly; SameSite=Lax{secure}"
    ))
    .expect("validated cookie names and base64url values form a header")
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::{BrowserAuthenticationFailure, canonical_session_cookie, session_cookie};

    #[test]
    fn canonical_cookie_parser_rejects_missing_duplicate_oversized_and_excessive_pairs() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            canonical_session_cookie(&headers, "linex_session"),
            Err(BrowserAuthenticationFailure::Missing)
        );
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("linex_session=one; linex_session=two"),
        );
        assert_eq!(
            canonical_session_cookie(&headers, "linex_session"),
            Err(BrowserAuthenticationFailure::Malformed)
        );

        let oversized = format!("other={}", "a".repeat(8 * 1024));
        headers.insert(header::COOKIE, HeaderValue::from_str(&oversized).unwrap());
        assert_eq!(
            canonical_session_cookie(&headers, "linex_session"),
            Err(BrowserAuthenticationFailure::Malformed)
        );

        let excessive = (0..65)
            .map(|index| format!("c{index}=x"))
            .collect::<Vec<_>>()
            .join(";");
        headers.insert(header::COOKIE, HeaderValue::from_str(&excessive).unwrap());
        assert_eq!(
            canonical_session_cookie(&headers, "linex_session"),
            Err(BrowserAuthenticationFailure::Malformed)
        );
    }

    #[test]
    fn issued_session_cookie_is_host_only_and_exactly_scoped() {
        let rendered = session_cookie("__Host-linex_session", "value", 60, true);
        let rendered = rendered.to_str().unwrap();
        assert!(rendered.contains("Path=/"));
        assert!(rendered.contains("HttpOnly"));
        assert!(rendered.contains("SameSite=Lax"));
        assert!(rendered.contains("Secure"));
        assert!(!rendered.contains("Domain="));
    }
}
