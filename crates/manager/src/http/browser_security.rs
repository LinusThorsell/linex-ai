//! Central CSRF enforcement and Manager response-header policy.

use axum::{
    http::{HeaderMap, HeaderName, HeaderValue, Method, header},
    response::Response,
};
use linex_application::AuthenticatedSession;
use subtle::ConstantTimeEq as _;

use crate::{auth::AuthState, auth::decode_cookie_secret};

pub const CSRF_HEADER: HeaderName = HeaderName::from_static("x-csrf-token");

const MANAGER_CSP: &str =
    "default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
const PERMISSIONS_POLICY: &str = "accelerometer=(), autoplay=(), camera=(), display-capture=(), encrypted-media=(), fullscreen=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), midi=(), payment=(), picture-in-picture=(), publickey-credentials-get=(), screen-wake-lock=(), usb=(), web-share=(), xr-spatial-tracking=()";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BrowserSecurityPolicy {
    production: bool,
}

impl BrowserSecurityPolicy {
    #[must_use]
    pub const fn development() -> Self {
        Self { production: false }
    }

    #[must_use]
    pub const fn production() -> Self {
        Self { production: true }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CsrfFailure {
    Rejected,
}

#[must_use]
pub const fn method_is_unsafe(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Validates the complete browser CSRF proof for an unsafe method.
///
/// # Errors
///
/// Returns [`CsrfFailure::Rejected`] for every missing, duplicate, malformed,
/// cross-origin, or session-mismatched input.
pub fn validate_csrf(
    method: &Method,
    headers: &HeaderMap,
    state: &AuthState,
    session: &AuthenticatedSession,
) -> Result<(), CsrfFailure> {
    if !method_is_unsafe(method) {
        return Ok(());
    }
    let origin = single_header(headers, &header::ORIGIN)?;
    if origin != state.ui_origin {
        return Err(CsrfFailure::Rejected);
    }
    if let Some(site) = optional_single_header(headers, &HeaderName::from_static("sec-fetch-site"))?
        && site != "same-origin"
        && site != "same-site"
    {
        return Err(CsrfFailure::Rejected);
    }
    validate_json_content_type(single_header(headers, &header::CONTENT_TYPE)?)?;
    let presented = decode_cookie_secret(single_header(headers, &CSRF_HEADER)?)
        .map_err(|_| CsrfFailure::Rejected)?;
    if !bool::from(presented.expose().ct_eq(session.csrf_token.expose())) {
        return Err(CsrfFailure::Rejected);
    }
    Ok(())
}

fn validate_json_content_type(value: &str) -> Result<(), CsrfFailure> {
    let mut parts = value.split(';');
    if !parts
        .next()
        .is_some_and(|part| part.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(CsrfFailure::Rejected);
    }
    let mut saw_charset = false;
    for parameter in parts {
        if saw_charset || !parameter.trim().eq_ignore_ascii_case("charset=utf-8") {
            return Err(CsrfFailure::Rejected);
        }
        saw_charset = true;
    }
    Ok(())
}

fn single_header<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Result<&'a str, CsrfFailure> {
    optional_single_header(headers, name)?.ok_or(CsrfFailure::Rejected)
}

fn optional_single_header<'a>(
    headers: &'a HeaderMap,
    name: &HeaderName,
) -> Result<Option<&'a str>, CsrfFailure> {
    let mut values = headers.get_all(name).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(CsrfFailure::Rejected);
    }
    value.to_str().map(Some).map_err(|_| CsrfFailure::Rejected)
}

pub fn apply_manager_headers(response: &mut Response, policy: BrowserSecurityPolicy) {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(MANAGER_CSP),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    headers.insert(
        HeaderName::from_static("x-xss-protection"),
        HeaderValue::from_static("0"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-opener-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-site"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if policy.production {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    } else {
        headers.remove(header::STRICT_TRANSPORT_SECURITY);
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, Method};

    use super::method_is_unsafe;

    #[test]
    fn every_method_except_get_head_and_options_is_unsafe() {
        for method in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert!(!method_is_unsafe(&method));
        }
        for method in [
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::CONNECT,
            Method::TRACE,
        ] {
            assert!(method_is_unsafe(&method));
        }
        let _ = HeaderMap::new();
    }
}
