use std::{collections::BTreeSet, fmt, time::Duration};

use linex_application::{
    AuthFailure, BoxFuture, ExternalIdentityProvider, NormalizedProviderIdentity, ProtocolSecret,
};
use linex_domain::{DisplayName, GitHubLogin, GitHubUserId, VerifiedEmail, VerifiedEmailSnapshot};
use reqwest::{Client, Response, header};
use url::Url;
use zeroize::Zeroizing;

use crate::dto::{EmailResponse, TokenExchangeResponse, UserResponse};

/// Exact authorization-response issuer published by GitHub.com for both OAuth clients.
pub const GITHUB_OAUTH_ISSUER: &str = "https://github.com/login/oauth";

const REQUIRED_SCOPES: [&str; 2] = ["read:user", "user:email"];
const TOKEN_BODY_LIMIT: usize = 64 * 1024;
const PROFILE_BODY_LIMIT: usize = 256 * 1024;
const EMAIL_PAGE_BODY_LIMIT: usize = 256 * 1024;
const EMAIL_TOTAL_BODY_LIMIT: usize = 1024 * 1024;
const MAX_EMAIL_PAGES: usize = 10;
const EMAILS_PER_PAGE: usize = 100;
const DISCOVERY_DEADLINE: Duration = Duration::from_secs(30);

/// Fixed production or explicitly injected non-production GitHub OAuth endpoints.
#[derive(Clone)]
pub struct GitHubOAuthEndpoints {
    authorize: Url,
    token: Url,
    api: Url,
}

impl fmt::Debug for GitHubOAuthEndpoints {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitHubOAuthEndpoints")
            .field("authorize", &self.authorize.as_str())
            .field("token", &self.token.as_str())
            .field("api", &self.api.as_str())
            .finish()
    }
}

impl GitHubOAuthEndpoints {
    /// GitHub.com endpoints. Production construction must use this value.
    ///
    /// # Panics
    ///
    /// Panics only if one of the compile-time GitHub URL constants is invalid.
    #[must_use]
    pub fn github_com() -> Self {
        Self {
            authorize: Url::parse("https://github.com/login/oauth/authorize")
                .expect("fixed GitHub authorization URL is valid"),
            token: Url::parse("https://github.com/login/oauth/access_token")
                .expect("fixed GitHub token URL is valid"),
            api: Url::parse("https://api.github.com/").expect("fixed GitHub API URL is valid"),
        }
    }

    /// Explicit development/test endpoints, rejected by production Manager configuration.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::Internal`] for a non-HTTP endpoint, missing host,
    /// embedded credentials, query string, or fragment.
    pub fn non_production(authorize: Url, token: Url, api: Url) -> Result<Self, AuthFailure> {
        for endpoint in [&authorize, &token, &api] {
            if !matches!(endpoint.scheme(), "http" | "https")
                || endpoint.username() != ""
                || endpoint.password().is_some()
                || endpoint.host_str().is_none()
                || endpoint.query().is_some()
                || endpoint.fragment().is_some()
            {
                return Err(AuthFailure::Internal);
            }
        }
        Ok(Self {
            authorize,
            token,
            api,
        })
    }
}

/// OAuth-only GitHub HTTP adapter. It never exposes or persists a human token.
pub struct GitHubOAuthAdapter {
    client_id: String,
    client_secret: Zeroizing<String>,
    api_version: String,
    endpoints: GitHubOAuthEndpoints,
    token_client: Client,
    api_client: Client,
}

impl fmt::Debug for GitHubOAuthAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitHubOAuthAdapter")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("api_version", &self.api_version)
            .field("endpoints", &self.endpoints)
            .finish_non_exhaustive()
    }
}

impl GitHubOAuthAdapter {
    /// Constructs the OAuth-only adapter with bounded, redirect-disabled clients.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::Internal`] for incomplete credentials, an
    /// unsupported API version, or HTTP-client construction failure.
    pub fn new(
        client_id: String,
        client_secret: String,
        api_version: String,
        endpoints: GitHubOAuthEndpoints,
    ) -> Result<Self, AuthFailure> {
        if client_id.is_empty() || client_secret.is_empty() || api_version != "2026-03-10" {
            return Err(AuthFailure::Internal);
        }
        let base = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .user_agent("linex-manager/0.1.0");
        let token_client = base.build().map_err(|_| AuthFailure::Internal)?;
        let api_client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .user_agent("linex-manager/0.1.0")
            .build()
            .map_err(|_| AuthFailure::Internal)?;
        Ok(Self {
            client_id,
            client_secret: Zeroizing::new(client_secret),
            api_version,
            endpoints,
            token_client,
            api_client,
        })
    }

    async fn request_json<T: serde::de::DeserializeOwned>(
        response: Response,
        limit: usize,
    ) -> Result<(T, usize), AuthFailure> {
        if response.status().is_redirection() {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        if !response.status().is_success() {
            return Err(AuthFailure::ProviderUnavailable);
        }
        Self::decode_json(response, limit).await
    }

    async fn request_json_allowing_error_status<T: serde::de::DeserializeOwned>(
        response: Response,
        limit: usize,
    ) -> Result<(T, usize), AuthFailure> {
        if response.status().is_redirection() {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        Self::decode_json(response, limit).await
    }

    async fn decode_json<T: serde::de::DeserializeOwned>(
        response: Response,
        limit: usize,
    ) -> Result<(T, usize), AuthFailure> {
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim();
        if content_type != "application/json" && !content_type.ends_with("+json") {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        if response
            .content_length()
            .is_some_and(|length| usize::try_from(length).map_or(true, |length| length > limit))
        {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        let mut response = response;
        let mut body = Zeroizing::new(Vec::new());
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AuthFailure::ProviderUnavailable)?
        {
            if body.len().saturating_add(chunk.len()) > limit {
                return Err(AuthFailure::InvalidProviderResponse);
            }
            body.extend_from_slice(&chunk);
        }
        let body_len = body.len();
        let value =
            serde_json::from_slice(&body).map_err(|_| AuthFailure::InvalidProviderResponse)?;
        Ok((value, body_len))
    }

    fn validate_scopes(raw: &str) -> Result<(), AuthFailure> {
        let values = raw.split(',').map(str::trim).collect::<Vec<_>>();
        if values
            .iter()
            .any(|value| value.is_empty() || value.bytes().any(|byte| byte.is_ascii_whitespace()))
        {
            return Err(AuthFailure::InvalidScope);
        }
        let actual = values.iter().copied().collect::<BTreeSet<_>>();
        if actual.len() != values.len() {
            return Err(AuthFailure::InvalidScope);
        }
        let required = REQUIRED_SCOPES.into_iter().collect::<BTreeSet<_>>();
        (actual == required)
            .then_some(())
            .ok_or(AuthFailure::InvalidScope)
    }

    fn validate_scope_header(response: &Response) -> Result<(), AuthFailure> {
        let scopes = response
            .headers()
            .get("x-oauth-scopes")
            .and_then(|value| value.to_str().ok())
            .ok_or(AuthFailure::InvalidScope)?;
        Self::validate_scopes(scopes)
    }

    async fn exchange_access_token(
        &self,
        authorization_code: &ProtocolSecret,
        pkce_verifier: &ProtocolSecret,
        callback_url: &str,
    ) -> Result<Zeroizing<String>, AuthFailure> {
        let response = self
            .token_client
            .post(self.endpoints.token.clone())
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("code", authorization_code.expose_text()?),
                ("redirect_uri", callback_url),
                ("code_verifier", pkce_verifier.expose_text()?),
            ])
            .send()
            .await
            .map_err(|_| AuthFailure::ProviderUnavailable)?;
        if response.status().is_redirection() {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        let success = response.status().is_success();
        let (exchange, _): (TokenExchangeResponse, _) =
            Self::request_json_allowing_error_status(response, TOKEN_BODY_LIMIT).await?;
        let mut token = match exchange {
            TokenExchangeResponse::Token(token) => token,
            TokenExchangeResponse::Error(error) => {
                return if error.error == "unverified_user_email" {
                    Err(AuthFailure::EmailVerificationRequired)
                } else if success {
                    Err(AuthFailure::InvalidProviderResponse)
                } else {
                    Err(AuthFailure::ProviderUnavailable)
                };
            }
        };
        if !success {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        if !token.token_type.eq_ignore_ascii_case("bearer") {
            return Err(AuthFailure::InvalidProviderResponse);
        }
        Self::validate_scopes(&token.scope)?;
        Ok(Zeroizing::new(core::mem::take(&mut token.access_token)))
    }

    async fn fetch_user(&self, access_token: &str) -> Result<UserResponse, AuthFailure> {
        let response = self
            .api_client
            .get(
                self.endpoints
                    .api
                    .join("user")
                    .map_err(|_| AuthFailure::Internal)?,
            )
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("x-github-api-version", &self.api_version)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|_| AuthFailure::ProviderUnavailable)?;
        Self::validate_scope_header(&response)?;
        let (user, _): (UserResponse, _) = Self::request_json(response, PROFILE_BODY_LIMIT).await?;
        Ok(user)
    }

    async fn fetch_emails(&self, access_token: &str) -> Result<Vec<EmailResponse>, AuthFailure> {
        let mut emails = Vec::new();
        let mut total_bytes = 0_usize;
        for page in 1..=MAX_EMAIL_PAGES {
            let mut url = self
                .endpoints
                .api
                .join("user/emails")
                .map_err(|_| AuthFailure::Internal)?;
            url.query_pairs_mut()
                .append_pair("per_page", &EMAILS_PER_PAGE.to_string())
                .append_pair("page", &page.to_string());
            let response = self
                .api_client
                .get(url)
                .header(header::ACCEPT, "application/vnd.github+json")
                .header("x-github-api-version", &self.api_version)
                .bearer_auth(access_token)
                .send()
                .await
                .map_err(|_| AuthFailure::ProviderUnavailable)?;
            Self::validate_scope_header(&response)?;
            let (page_values, page_bytes): (Vec<EmailResponse>, _) =
                Self::request_json(response, EMAIL_PAGE_BODY_LIMIT).await?;
            total_bytes = total_bytes.saturating_add(page_bytes);
            if total_bytes > EMAIL_TOTAL_BODY_LIMIT {
                return Err(AuthFailure::InvalidProviderResponse);
            }
            let count = page_values.len();
            if emails.len().saturating_add(count) > MAX_EMAIL_PAGES * EMAILS_PER_PAGE {
                return Err(AuthFailure::InvalidProviderResponse);
            }
            emails.extend(page_values);
            if count < EMAILS_PER_PAGE {
                return Ok(emails);
            }
        }
        Err(AuthFailure::InvalidProviderResponse)
    }

    async fn discover_inner(
        &self,
        authorization_code: ProtocolSecret,
        pkce_verifier: ProtocolSecret,
        callback_url: &str,
    ) -> Result<NormalizedProviderIdentity, AuthFailure> {
        let access_token = self
            .exchange_access_token(&authorization_code, &pkce_verifier, callback_url)
            .await?;
        let user = self.fetch_user(access_token.as_str()).await?;
        let email_dtos = self.fetch_emails(access_token.as_str()).await?;

        let emails = email_dtos
            .into_iter()
            .filter(|email| email.verified)
            .map(|email| VerifiedEmail::new(email.email, email.primary))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| AuthFailure::InvalidProviderResponse)?;
        let result = NormalizedProviderIdentity {
            github_user_id: GitHubUserId::new(user.id)
                .map_err(|_| AuthFailure::InvalidProviderResponse)?,
            login: GitHubLogin::new(user.login)
                .map_err(|_| AuthFailure::InvalidProviderResponse)?,
            display_name: user
                .name
                .as_deref()
                .map(DisplayName::new)
                .transpose()
                .map_err(|_| AuthFailure::InvalidProviderResponse)?
                .flatten(),
            verified_emails: VerifiedEmailSnapshot::new(emails)
                .map_err(|_| AuthFailure::InvalidProviderResponse)?,
        };
        drop(access_token);
        Ok(result)
    }
}

impl ExternalIdentityProvider for GitHubOAuthAdapter {
    fn authorization_url(
        &self,
        state: &ProtocolSecret,
        pkce_challenge: &str,
        callback_url: &str,
    ) -> Result<String, AuthFailure> {
        let mut url = self.endpoints.authorize.clone();
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", callback_url)
            .append_pair("scope", "read:user user:email")
            .append_pair("state", state.expose_text()?)
            .append_pair("code_challenge", pkce_challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    fn discover<'a>(
        &'a self,
        authorization_code: ProtocolSecret,
        pkce_verifier: ProtocolSecret,
        callback_url: &'a str,
    ) -> BoxFuture<'a, Result<NormalizedProviderIdentity, AuthFailure>> {
        Box::pin(async move {
            tokio::time::timeout(
                DISCOVERY_DEADLINE,
                self.discover_inner(authorization_code, pkce_verifier, callback_url),
            )
            .await
            .map_err(|_| AuthFailure::ProviderUnavailable)?
        })
    }
}
