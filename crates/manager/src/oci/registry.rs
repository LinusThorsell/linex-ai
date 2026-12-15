use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use linex_application::{
    BoxFuture,
    secrets::oci::{OciFailure as Failure, OciRegistryCheck, RegistryCredential},
};
use linex_domain::secrets::RegistryRepository;
use reqwest::{
    Client, Response, StatusCode,
    header::{ACCEPT, AUTHORIZATION, HeaderValue, WWW_AUTHENTICATE},
};
use serde::Deserialize;
use url::Url;
use zeroize::Zeroizing;

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const RESPONSE_LIMIT: usize = 32 * 1024;
const MAX_DNS_ADDRESSES: usize = 16;
const QUOTE: char = '\u{22}';

#[derive(Default)]
pub struct RegistryClient;

#[derive(Deserialize)]
struct RepositoryName<'a> {
    name: &'a str,
}

#[derive(Deserialize)]
struct Token<'a> {
    token: Option<&'a str>,
    access_token: Option<&'a str>,
}

impl OciRegistryCheck for RegistryClient {
    fn check<'a>(
        &'a self,
        target: &'a RegistryRepository,
        credential: RegistryCredential,
    ) -> BoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move {
            tokio::time::timeout(PROBE_TIMEOUT, async {
                let mut registry = Registry::connect(target).await?;
                let target_url = registry.resource("tags/list?n=1")?;
                let response = registry
                    .get(target_url, "application/json", || basic(&credential))
                    .await?;
                if registry.authorization.is_none() {
                    return Err(Failure::Unverified);
                }
                let response = bounded_body(response, RESPONSE_LIMIT).await?;
                let tags: RepositoryName<'_> =
                    serde_json::from_slice(&response).map_err(|_| Failure::Unverified)?;
                if tags.name != target.repository() {
                    return Err(Failure::Unverified);
                }
                Ok(())
            })
            .await
            .map_err(|_| Failure::Timeout)?
        })
    }
}

/// A single, TLS-verified origin and immutable DNS snapshot per operation.
pub(super) struct Registry<'a> {
    client: Client,
    target: &'a RegistryRepository,
    origin: Url,
    authorization: Option<HeaderValue>,
}

impl<'a> Registry<'a> {
    pub(super) async fn connect(target: &'a RegistryRepository) -> Result<Self, Failure> {
        let hostname = target.hostname();
        let origin =
            Url::parse(&format!("https://{hostname}/")).map_err(|_| Failure::PolicyDenied)?;
        if origin.host_str() != Some(hostname) {
            return Err(Failure::PolicyDenied);
        }
        let addresses =
            tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((hostname, 443)))
                .await
                .map_err(|_| Failure::Timeout)?
                .map_err(|_| Failure::Unavailable)?;
        let addresses = validate_addresses(addresses)?;
        let client = Client::builder()
            .https_only(true)
            .no_proxy()
            .referer(false)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(PROBE_TIMEOUT)
            .resolve_to_addrs(hostname, &addresses)
            .build()
            .map_err(|_| Failure::Unavailable)?;
        Ok(Self {
            client,
            target,
            origin,
            authorization: None,
        })
    }

    pub(super) fn resource(&self, suffix: &str) -> Result<Url, Failure> {
        self.origin
            .join(&format!("v2/{}/{suffix}", self.target.repository()))
            .map_err(|_| Failure::PolicyDenied)
    }

    pub(super) async fn get(
        &mut self,
        url: Url,
        accept: &str,
        credential: impl FnOnce() -> Result<HeaderValue, Failure>,
    ) -> Result<Response, Failure> {
        let expected = format!("/v2/{}/", self.target.repository());
        if url.origin() != self.origin.origin() || !url.path().starts_with(&expected) {
            return Err(Failure::PolicyDenied);
        }
        let mut response = self
            .send(url.clone(), accept, self.authorization.clone())
            .await?;
        if response.status() == StatusCode::UNAUTHORIZED && self.authorization.is_none() {
            let challenge = Challenge::parse(&response, &self.origin, self.target.repository())?;
            drop(response);
            let basic = credential()?;
            let auth = match challenge {
                Challenge::Basic => basic,
                Challenge::Bearer(token_url) => self.token(token_url, basic).await?,
            };
            response = self.send(url, accept, Some(auth.clone())).await?;
            self.authorization = Some(auth);
        }
        accepted(response)
    }

    async fn send(
        &self,
        url: Url,
        accept: &str,
        auth: Option<HeaderValue>,
    ) -> Result<Response, Failure> {
        let mut request = self.client.get(url).header(ACCEPT, accept);
        if let Some(auth) = auth {
            request = request.header(AUTHORIZATION, auth);
        }
        request.send().await.map_err(|error| network_error(&error))
    }

    async fn token(&self, url: Url, authorization: HeaderValue) -> Result<HeaderValue, Failure> {
        let response = accepted(
            self.send(url, "application/json", Some(authorization))
                .await?,
        )?;
        let body = bounded_body(response, RESPONSE_LIMIT).await?;
        // Borrow directly from the zeroized response buffer. Escaped token strings are invalid.
        let response: Token<'_> = serde_json::from_slice(&body).map_err(|_| Failure::Unverified)?;
        let token = match (response.token, response.access_token) {
            (Some(token), None) | (None, Some(token)) => token,
            (Some(a), Some(b)) if a == b => a,
            _ => return Err(Failure::Unverified),
        };
        if token.is_empty()
            || token.len() > 8192
            || !token.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
            })
        {
            return Err(Failure::Unverified);
        }
        sensitive(&Zeroizing::new(format!("Bearer {token}")))
    }
}

pub(super) fn network_error(error: &reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::Timeout
    } else {
        Failure::Unavailable
    }
}

fn accepted(response: Response) -> Result<Response, Failure> {
    match response.status() {
        StatusCode::OK => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Denied),
        StatusCode::NOT_FOUND => Err(Failure::Missing),
        StatusCode::TOO_MANY_REQUESTS => Err(Failure::RateLimited),
        status if status.is_redirection() => Err(Failure::PolicyDenied),
        _ => Err(Failure::Unavailable),
    }
}

pub(super) async fn bounded_body(
    mut response: Response,
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>, Failure> {
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| network_error(&error))?
    {
        if chunk.len() > limit.saturating_sub(body.len()) {
            return Err(Failure::Unverified);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(super) fn basic(credential: &RegistryCredential) -> Result<HeaderValue, Failure> {
    let (username, password) = credential.fields().ok_or(Failure::Denied)?;
    let clear = Zeroizing::new(format!("{username}:{password}"));
    let encoded = Zeroizing::new(STANDARD.encode(clear.as_bytes()));
    basic_encoded(&encoded)
}

pub(super) fn basic_encoded(encoded: &str) -> Result<HeaderValue, Failure> {
    sensitive(&Zeroizing::new(format!("Basic {encoded}")))
}

fn sensitive(value: &str) -> Result<HeaderValue, Failure> {
    let mut header = HeaderValue::from_str(value).map_err(|_| Failure::Unverified)?;
    header.set_sensitive(true);
    Ok(header)
}

enum Challenge {
    Basic,
    Bearer(Url),
}

impl Challenge {
    fn parse(response: &Response, origin: &Url, repository: &str) -> Result<Self, Failure> {
        let values = response.headers().get_all(WWW_AUTHENTICATE);
        let mut values = values.iter();
        let value = values
            .next()
            .and_then(|value| value.to_str().ok())
            .ok_or(Failure::Denied)?;
        if values.next().is_some() {
            return Err(Failure::PolicyDenied);
        }
        Self::from_value(value, origin, repository)
    }

    fn from_value(value: &str, origin: &Url, repository: &str) -> Result<Self, Failure> {
        let (scheme, parameters) = value.split_once(' ').ok_or(Failure::PolicyDenied)?;
        if parameters.len() > 2048 {
            return Err(Failure::PolicyDenied);
        }
        let mut realm = None;
        let mut service = None;
        let mut scope = None;
        for param in parameters.split(',') {
            let (key, value) = param.trim().split_once('=').ok_or(Failure::PolicyDenied)?;
            let value = value
                .strip_prefix(QUOTE)
                .and_then(|v| v.strip_suffix(QUOTE))
                .ok_or(Failure::PolicyDenied)?;
            if value.contains([QUOTE, '\\']) || value.bytes().any(|b| b.is_ascii_control()) {
                return Err(Failure::PolicyDenied);
            }
            let slot = match key {
                "realm" => &mut realm,
                "service" => &mut service,
                "scope" => &mut scope,
                _ => return Err(Failure::PolicyDenied),
            };
            if slot.replace(value).is_some() {
                return Err(Failure::PolicyDenied);
            }
        }
        let realm = realm
            .filter(|v| !v.is_empty())
            .ok_or(Failure::PolicyDenied)?;
        if scheme.eq_ignore_ascii_case("Basic") && service.is_none() && scope.is_none() {
            return Ok(Self::Basic);
        }
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(Failure::PolicyDenied);
        }
        let read_scope = format!("repository:{repository}:pull");
        if scope.is_some_and(|scope| scope != read_scope) {
            return Err(Failure::PolicyDenied);
        }
        Self::bearer_realm(origin, realm, service, &read_scope).map(Self::Bearer)
    }

    fn bearer_realm(
        origin: &Url,
        realm: &str,
        service: Option<&str>,
        scope: &str,
    ) -> Result<Url, Failure> {
        // Require an explicit, canonical authority. URL normalization must not
        // repair a provider-supplied realm before the destination is checked.
        let prefix = origin.as_str();
        let path = realm.strip_prefix(prefix).ok_or(Failure::PolicyDenied)?;
        if path.is_empty()
            || path.starts_with("v2/")
            || path.split('/').any(|part| {
                part.is_empty()
                    || matches!(part, "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
            || service.is_some_and(|value| Some(value) != origin.host_str())
        {
            return Err(Failure::PolicyDenied);
        }
        let mut url = origin.join(path).map_err(|_| Failure::PolicyDenied)?;
        if let Some(service) = service {
            url.query_pairs_mut().append_pair("service", service);
        }
        url.query_pairs_mut().append_pair("scope", scope);
        Ok(url)
    }
}

fn validate_addresses(
    addresses: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, Failure> {
    let mut accepted = Vec::new();
    for address in addresses {
        if address.port() != 443 || !public_address(address.ip()) {
            return Err(Failure::PolicyDenied);
        }
        if !accepted.contains(&address) {
            if accepted.len() == MAX_DNS_ADDRESSES {
                return Err(Failure::PolicyDenied);
            }
            accepted.push(address);
        }
    }
    if accepted.is_empty() {
        return Err(Failure::Unavailable);
    }
    Ok(accepted)
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_ipv4(ip),
        IpAddr::V6(ip) => public_ipv6(ip),
    }
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 31, 196, _]
            | [192, 52, 193, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [192, 175, 48, _]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

fn public_ipv6(ip: Ipv6Addr) -> bool {
    matches!(ip.segments()[0], 0x2000..=0x3fff)
        && !matches!(
            ip.segments(),
            [0x2001, 0..=0x01ff | 0x0db8, ..]
                | [0x2002, ..]
                | [0x2620, 0x004f, 0x8000, ..]
                | [0x3fff, 0..=0x0fff, ..]
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_any_nonpublic_address_in_the_dns_snapshot() {
        for address in [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.1",
            "100.100.100.200",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "198.18.0.1",
            "198.51.100.10",
            "203.0.113.1",
            "224.1.1.1",
            "240.0.0.1",
            "::",
            "::1",
            "::ffff:8.8.8.8",
            "64:ff9b::a00:1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "2001::1",
            "2002:0808:0808::1",
            "3fff::1",
        ] {
            let denied = SocketAddr::new(address.parse().unwrap(), 443);
            let public = "8.8.8.8:443".parse().unwrap();
            assert_eq!(
                validate_addresses([public, denied]),
                Err(Failure::PolicyDenied),
                "{address}"
            );
        }
        let four = "8.8.8.8:443".parse().unwrap();
        let six = "[2606:4700:4700::1111]:443".parse().unwrap();
        assert_eq!(
            validate_addresses([four, six, four]).unwrap(),
            vec![four, six]
        );
        assert_eq!(validate_addresses([]), Err(Failure::Unavailable));
    }

    #[test]
    fn bearer_challenges_are_same_origin_and_one_pull_scope() {
        let origin = Url::parse("https://registry.oci-broker.dev/").unwrap();
        let scope = "team/private";
        let denied = [
            r#"Bearer realm="http://registry.oci-broker.dev/token""#,
            r#"Bearer realm="https://registry.oci-broker.dev.attacker.org/token""#,
            r#"Bearer realm="https://registry.oci-broker.dev@attacker.org/token""#,
            r#"Bearer realm="https://registry.oci-broker.dev:444/token""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token?scope=registry:catalog:*""#,
            r#"Bearer realm="https://registry.oci-broker.dev/%2e%2e/token""#,
            r#"Bearer realm="https://registry.oci-broker.dev/v2/team/other/tags/list""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token",scope="repository:team/private:pull,push""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token",scope="repository:team/private-extra:pull""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token",scope="repository:team/private:pull repository:other:pull""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token",service="other.oci-broker.dev""#,
            r#"Bearer realm="https://registry.oci-broker.dev/token",realm="https://registry.oci-broker.dev/alternate""#,
        ];
        for input in denied {
            assert!(matches!(
                Challenge::from_value(input, &origin, scope),
                Err(Failure::PolicyDenied)
            ));
        }
        let accepted = r#"Bearer realm="https://registry.oci-broker.dev/token",service="registry.oci-broker.dev",scope="repository:team/private:pull""#;
        let Challenge::Bearer(token) = Challenge::from_value(accepted, &origin, scope).unwrap()
        else {
            panic!("expected scoped Bearer authorization");
        };
        assert_eq!(token.path(), "/token");
        assert_eq!(
            token
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect::<Vec<_>>(),
            vec![
                ("service".into(), "registry.oci-broker.dev".into()),
                ("scope".into(), "repository:team/private:pull".into()),
            ],
        );
    }
}
