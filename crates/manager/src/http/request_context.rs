//! Authoritative request correlation and trusted proxy metadata.

use std::{net::IpAddr, time::Instant};

use axum::{
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::{HeaderMap, HeaderValue, header::HeaderName},
    middleware::Next,
    response::{IntoResponse, Response},
};
use ipnet::IpNet;
use linex_domain::{CorrelationId, ErrorCode};

use super::browser_security::{self, BrowserSecurityPolicy};
use super::error::ApiError;
use crate::auth::AuthState;

static X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Trusted immediate-peer networks.
#[derive(Clone, Debug, Default)]
pub struct ProxyPolicy {
    networks: Vec<IpNet>,
}

/// Router-owned request-context state with the configured OAuth clean fallback.
#[derive(Clone)]
pub(crate) struct OAuthRequestContextState {
    proxy_policy: ProxyPolicy,
    auth_state: Option<AuthState>,
    browser_security: BrowserSecurityPolicy,
}

impl OAuthRequestContextState {
    pub(crate) fn new(
        proxy_policy: ProxyPolicy,
        auth_state: Option<AuthState>,
        browser_security: BrowserSecurityPolicy,
    ) -> Self {
        Self {
            proxy_policy,
            auth_state,
            browser_security,
        }
    }
}

impl ProxyPolicy {
    #[must_use]
    pub fn new(networks: Vec<IpNet>) -> Self {
        Self { networks }
    }

    fn trusts(&self, address: IpAddr) -> bool {
        self.networks
            .iter()
            .any(|network| network.contains(&address))
    }
}

/// Normalized request origin metadata for later authorization/audit consumers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestMetadata {
    pub peer_ip: IpAddr,
    pub client_ip: IpAddr,
    pub forwarded_scheme: Option<ForwardedScheme>,
    pub peer_is_trusted_proxy: bool,
}

/// Forwarded scheme accepted from a trusted proxy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForwardedScheme {
    Http,
    Https,
}

/// Install authoritative request metadata and emit one safe completion event.
///
/// # Panics
///
/// Panics only if a canonical lowercase UUID cannot be represented as an HTTP
/// header value, which its fixed ASCII representation guarantees cannot occur.
pub async fn middleware(
    State(proxy_policy): State<ProxyPolicy>,
    request: Request,
    next: Next,
) -> Response {
    middleware_inner(
        &proxy_policy,
        None,
        BrowserSecurityPolicy::development(),
        request,
        next,
    )
    .await
}

pub(crate) async fn oauth_middleware(
    State(state): State<OAuthRequestContextState>,
    request: Request,
    next: Next,
) -> Response {
    middleware_inner(
        &state.proxy_policy,
        state.auth_state.as_ref(),
        state.browser_security,
        request,
        next,
    )
    .await
}

async fn middleware_inner(
    proxy_policy: &ProxyPolicy,
    auth_state: Option<&AuthState>,
    browser_security_policy: BrowserSecurityPolicy,
    mut request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    let request_id = CorrelationId::generate();
    request.extensions_mut().insert(request_id);
    request.headers_mut().remove(&X_REQUEST_ID);

    let peer = request
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map(|connect| connect.0.ip());
    let metadata = peer.map(|peer_ip| derive_metadata(peer_ip, request.headers(), proxy_policy));
    for name in [
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-proto",
        "x-forwarded-host",
        "x-forwarded-port",
    ] {
        request.headers_mut().remove(name);
    }
    let trusted_proxy = peer.is_some_and(|ip| proxy_policy.trusts(ip));
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("<unmatched>", MatchedPath::as_str)
        .to_owned();

    let callback_fallback = || {
        auth_state.and_then(|state| match route.as_str() {
            "/api/v1/auth/github/callback" => {
                Some(super::auth::callback_context_failure_response(state))
            }
            "/api/v1/connections/github/callback" => {
                Some(super::github_connections::authorization::context_failure_response(state))
            }
            _ => None,
        })
    };
    let mut response = match metadata {
        Some(Ok(metadata)) => {
            request.extensions_mut().insert(metadata);
            next.run(request).await
        }
        Some(Err(())) => callback_fallback().map_or_else(
            || ApiError::new(ErrorCode::InvalidRequest, request_id).into_response(),
            |response| {
                tracing::warn!(
                    target: "linex_manager",
                    request_id = %request_id,
                    failure_category = "invalid_request_metadata",
                    "OAuth callback used its clean context-failure redirect"
                );
                response
            },
        ),
        None => callback_fallback().map_or_else(
            || ApiError::new(ErrorCode::InternalError, request_id).into_response(),
            |response| {
                tracing::warn!(
                    target: "linex_manager",
                    request_id = %request_id,
                    failure_category = "missing_peer_metadata",
                    "OAuth callback used its clean context-failure redirect"
                );
                response
            },
        ),
    };
    let request_id_header = HeaderValue::from_str(&request_id.to_string())
        .expect("a canonical UUID is always an HTTP header value");
    response
        .headers_mut()
        .insert(X_REQUEST_ID.clone(), request_id_header);
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    browser_security::apply_manager_headers(&mut response, browser_security_policy);
    tracing::info!(
        target: "linex_manager",
        request_id = %request_id,
        method = %method,
        route = %route,
        status_code = response.status().as_u16(),
        latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        trusted_proxy,
        result = if response.status().is_success() { "success" } else { "failure" },
        "http_request"
    );
    response
}

fn derive_metadata(
    peer_ip: IpAddr,
    headers: &HeaderMap,
    policy: &ProxyPolicy,
) -> Result<RequestMetadata, ()> {
    if !policy.trusts(peer_ip) {
        return Ok(RequestMetadata {
            peer_ip,
            client_ip: peer_ip,
            forwarded_scheme: None,
            peer_is_trusted_proxy: false,
        });
    }

    let standard = parse_forwarded(headers)?;
    let legacy = parse_x_forwarded(headers)?;
    let chosen = match (standard, legacy) {
        (Some(left), Some(right)) if left == right => Some(left),
        (Some(_), Some(_)) => return Err(()),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    };
    let (client_ip, forwarded_scheme) = if let Some(value) = chosen {
        (
            resolve_client_ip(&value.hops, peer_ip, policy)?,
            value.scheme,
        )
    } else {
        (peer_ip, None)
    };
    Ok(RequestMetadata {
        peer_ip,
        client_ip,
        forwarded_scheme,
        peer_is_trusted_proxy: true,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ForwardedValue {
    hops: Vec<IpAddr>,
    scheme: Option<ForwardedScheme>,
}

fn parse_forwarded(headers: &HeaderMap) -> Result<Option<ForwardedValue>, ()> {
    let values = headers.get_all("forwarded");
    if values.iter().next().is_none() {
        return Ok(None);
    }
    let joined = join_header_values(values.iter())?;
    let mut hops = Vec::new();
    let mut scheme = None;
    for element in joined.split(',') {
        let mut element_ip = None;
        let mut element_scheme = None;
        for parameter in element.split(';') {
            let (name, raw) = parameter.trim().split_once('=').ok_or(())?;
            let raw = unquote(raw.trim())?;
            if name.eq_ignore_ascii_case("for") {
                if element_ip.is_some() {
                    return Err(());
                }
                element_ip = Some(parse_forwarded_ip(raw)?);
            } else if name.eq_ignore_ascii_case("proto") {
                if element_scheme.is_some() {
                    return Err(());
                }
                element_scheme = Some(parse_scheme(raw)?);
            }
        }
        hops.push(element_ip.ok_or(())?);
        // Only the rightmost element was appended by the trusted edge peer.
        // Earlier elements can be supplied by an untrusted client or hop.
        scheme = element_scheme;
    }
    if hops.is_empty() {
        return Err(());
    }
    Ok(Some(ForwardedValue { hops, scheme }))
}

fn parse_x_forwarded(headers: &HeaderMap) -> Result<Option<ForwardedValue>, ()> {
    let forwarded_for = headers.get_all("x-forwarded-for");
    let forwarded_proto = headers.get_all("x-forwarded-proto");
    let has_for = forwarded_for.iter().next().is_some();
    let has_proto = forwarded_proto.iter().next().is_some();
    if !has_for && !has_proto {
        return Ok(None);
    }
    if !has_for {
        return Err(());
    }
    let joined_for = join_header_values(forwarded_for.iter())?;
    let hops = joined_for
        .split(',')
        .map(|part| parse_forwarded_ip(part.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    if hops.is_empty() {
        return Err(());
    }
    let scheme = if has_proto {
        let joined_proto = join_header_values(forwarded_proto.iter())?;
        let parsed = joined_proto
            .split(',')
            .map(|part| parse_scheme(part.trim()))
            .collect::<Result<Vec<_>, _>>()?;
        // Legacy values have no per-element association. Require one scheme
        // per forwarded hop and use only the trusted edge peer's final value.
        if parsed.len() != hops.len() {
            return Err(());
        }
        parsed.last().copied()
    } else {
        None
    };
    Ok(Some(ForwardedValue { hops, scheme }))
}

fn join_header_values<'a>(values: impl Iterator<Item = &'a HeaderValue>) -> Result<String, ()> {
    let mut joined = String::new();
    for value in values {
        if !joined.is_empty() {
            joined.push(',');
        }
        joined.push_str(value.to_str().map_err(|_| ())?);
    }
    Ok(joined)
}

fn unquote(value: &str) -> Result<&str, ()> {
    if let Some(inner) = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
    {
        if inner.contains(['"', '\\']) {
            return Err(());
        }
        Ok(inner)
    } else if value.contains('"') {
        Err(())
    } else {
        Ok(value)
    }
}

fn parse_forwarded_ip(value: &str) -> Result<IpAddr, ()> {
    if value.eq_ignore_ascii_case("unknown") || value.starts_with('_') {
        return Err(());
    }
    if let Ok(ip) = value.parse() {
        return Ok(ip);
    }
    if let Ok(socket) = value.parse::<std::net::SocketAddr>() {
        return Ok(socket.ip());
    }
    if let Some(bracketed) = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return bracketed.parse().map_err(|_| ());
    }
    Err(())
}

fn parse_scheme(value: &str) -> Result<ForwardedScheme, ()> {
    if value.eq_ignore_ascii_case("http") {
        Ok(ForwardedScheme::Http)
    } else if value.eq_ignore_ascii_case("https") {
        Ok(ForwardedScheme::Https)
    } else {
        Err(())
    }
}

fn resolve_client_ip(hops: &[IpAddr], peer: IpAddr, policy: &ProxyPolicy) -> Result<IpAddr, ()> {
    let mut chain = hops.to_vec();
    chain.push(peer);
    chain
        .into_iter()
        .rev()
        .find(|address| !policy.trusts(*address))
        .or_else(|| hops.first().copied())
        .ok_or(())
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderMap;

    use super::{ForwardedScheme, ProxyPolicy, derive_metadata};

    #[test]
    fn direct_peer_cannot_spoof_forwarding_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "203.0.113.10".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let peer = "198.51.100.2".parse().unwrap();

        let metadata = derive_metadata(peer, &headers, &ProxyPolicy::default()).unwrap();

        assert_eq!(metadata.client_ip, peer);
        assert_eq!(metadata.forwarded_scheme, None);
        assert!(!metadata.peer_is_trusted_proxy);
    }

    #[test]
    fn trusted_dual_headers_must_agree() {
        let mut headers = HeaderMap::new();
        headers.insert("forwarded", "for=203.0.113.10;proto=https".parse().unwrap());
        headers.insert("x-forwarded-for", "203.0.113.10".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let peer = "10.0.0.2".parse().unwrap();
        let policy = ProxyPolicy::new(vec!["10.0.0.0/8".parse().unwrap()]);

        let metadata = derive_metadata(peer, &headers, &policy).unwrap();
        assert_eq!(
            metadata.client_ip,
            "203.0.113.10".parse::<std::net::IpAddr>().unwrap()
        );
        assert_eq!(metadata.forwarded_scheme, Some(ForwardedScheme::Https));

        headers.insert("x-forwarded-for", "203.0.113.11".parse().unwrap());
        assert!(derive_metadata(peer, &headers, &policy).is_err());
    }

    #[test]
    fn trusted_forwarded_scheme_comes_only_from_the_edge_element() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "forwarded",
            "for=198.51.100.8;proto=https, for=203.0.113.10"
                .parse()
                .unwrap(),
        );
        let peer = "10.0.0.2".parse().unwrap();
        let policy = ProxyPolicy::new(vec!["10.0.0.0/8".parse().unwrap()]);

        let metadata = derive_metadata(peer, &headers, &policy).unwrap();

        assert_eq!(
            metadata.client_ip,
            "203.0.113.10".parse::<std::net::IpAddr>().unwrap()
        );
        assert_eq!(metadata.forwarded_scheme, None);
    }

    #[test]
    fn trusted_legacy_scheme_must_align_with_the_edge_hop() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            "198.51.100.8, 203.0.113.10".parse().unwrap(),
        );
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let peer = "10.0.0.2".parse().unwrap();
        let policy = ProxyPolicy::new(vec!["10.0.0.0/8".parse().unwrap()]);

        assert!(derive_metadata(peer, &headers, &policy).is_err());

        headers.insert("x-forwarded-proto", "http, https".parse().unwrap());
        let metadata = derive_metadata(peer, &headers, &policy).unwrap();
        assert_eq!(metadata.forwarded_scheme, Some(ForwardedScheme::Https));
    }
}
