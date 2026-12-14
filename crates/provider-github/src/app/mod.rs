//! GitHub App protocol. No token, response body or signing key crosses a port.
mod discovery;
mod dto;
mod factory;
mod setup;
pub use factory::GitHubAppFactory;
mod signing;
mod webhook;
pub use webhook::GitHubAppWebhookVerifier;

#[cfg(test)]
#[path = "../../tests/support/app_protocol.rs"]
mod tests;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    BoxFuture, Clock, ProtocolSecret, TenantContext,
    connections::limiter::Reservation,
    git_connections::{
        PermissionLevel, PermissionRequirement, RepositoryAccessOperation, RepositoryPermission,
    },
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, GitInstallationAccess,
        GitInstallationDiscoveryAccess, GitInstallationProvider, InstallationAuthorization,
        InstallationCandidate, InstallationDiscoveryScope, InstallationRequestTarget,
        InstallationSnapshot, InstalledRepository, Observation, Operation, ProviderFailure,
        ProviderKind, ProviderMetadata, ProviderResult, RateObservation, RefName,
        RepositoryInspection, RepositorySelection, Resource, ResourceScope, UntrustedText,
        VersionLabel,
    },
};
use linex_domain::UtcTimestamp;
use reqwest::{Client, Response, StatusCode, header};
use serde::de::DeserializeOwned;
use signing::AppSigner;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
use url::Url;
use zeroize::Zeroizing;

pub const GITHUB_APP_API_VERSION: &str = "2026-03-10";
const API: &str = "https://api.github.com/";
const AUTHORIZE: &str = "https://github.com/login/oauth/authorize";
const TOKEN: &str = "https://github.com/login/oauth/access_token";
const MAX_BODY: usize = 1_048_576;
const MAX_ITEMS: usize = 1000;
const PAGE_SIZE: usize = 100;

/// Separate from human OAuth configuration, with no arbitrary endpoint input.
pub struct GitHubAppAdapter {
    client: Client,
    app_id: u64,
    client_id: String,
    client_secret: ProtocolSecret,
    signer: AppSigner,
    access: Arc<dyn GitInstallationAccess>,
    clock: Arc<dyn Clock>,
}
impl core::fmt::Debug for GitHubAppAdapter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GitHubAppAdapter(<redacted>)")
    }
}

#[derive(Clone, Copy)]
enum RequestAdmission<'a> {
    Installation {
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    },
    Discovery {
        scope: InstallationDiscoveryScope,
        access: &'a dyn GitInstallationDiscoveryAccess,
    },
}

impl RequestAdmission<'_> {
    async fn reserve(
        self,
        adapter: &GitHubAppAdapter,
        context: TenantContext,
        operation: Operation,
    ) -> Result<Reservation, ProviderFailure> {
        match self {
            Self::Installation { scope, target } => {
                validate_scope(context, scope, operation)?;
                adapter.access.authorize(context, scope, target).await
            }
            Self::Discovery { scope, access } => {
                if scope.organization_id != context.organization_id() {
                    return Err(failure(operation, FailureKind::Denied));
                }
                access.authorize(context, scope).await
            }
        }
    }

    async fn recheck(
        self,
        adapter: &GitHubAppAdapter,
        context: TenantContext,
    ) -> Result<(), ProviderFailure> {
        match self {
            Self::Installation { scope, target } => {
                adapter.access.recheck(context, scope, target).await
            }
            Self::Discovery { scope, access } => access.recheck(context, scope).await,
        }
    }

    async fn observe(
        self,
        adapter: &GitHubAppAdapter,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> Result<(), ProviderFailure> {
        match self {
            Self::Installation { .. } => adapter.access.observe(reservation, rate, throttled).await,
            Self::Discovery { scope, access } => {
                access.observe(scope, reservation, rate, throttled).await
            }
        }
    }
}

impl GitHubAppAdapter {
    /// # Errors
    /// Fails safely for invalid credentials, signing key or HTTP client.
    pub fn new(
        app_id: u64,
        client_id: String,
        client_secret: ProtocolSecret,
        private_key_pem: &ProtocolSecret,
        access: Arc<dyn GitInstallationAccess>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ProviderFailure> {
        validate_credentials(&client_id, &client_secret)?;
        let signer = AppSigner::new(app_id, private_key_pem)?;
        let client = Self::client_builder()
            .build()
            .map_err(|_| failure(Operation::GitInstallationRead, FailureKind::Permanent))?;
        Ok(Self {
            client,
            app_id,
            client_id,
            client_secret,
            signer,
            access,
            clock,
        })
    }

    fn client_builder() -> reqwest::ClientBuilder {
        Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(2)
            .user_agent("linex-manager/0.1.0")
    }

    async fn request<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        request: reqwest::RequestBuilder,
        operation: Operation,
    ) -> ProviderResult<T> {
        self.admitted_request(
            context,
            scope,
            InstallationRequestTarget::VerifyInstallation,
            request,
            operation,
        )
        .await
    }

    async fn repository_request<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        repository: &Resource,
        request: reqwest::RequestBuilder,
    ) -> ProviderResult<T> {
        self.admitted_request(
            context,
            &repository.scope,
            InstallationRequestTarget::InspectRepository(repository.id.clone()),
            request,
            Operation::GitInstallationRead,
        )
        .await
    }

    async fn admitted_request<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        target: InstallationRequestTarget,
        request: reqwest::RequestBuilder,
        operation: Operation,
    ) -> ProviderResult<T> {
        self.send_request(
            context,
            RequestAdmission::Installation {
                scope,
                target: &target,
            },
            request,
            operation,
        )
        .await
    }

    async fn send_request<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        admission: RequestAdmission<'_>,
        request: reqwest::RequestBuilder,
        operation: Operation,
    ) -> ProviderResult<T> {
        let reservation = admission.reserve(self, context, operation).await?;
        let request = request
            .build()
            .map_err(|_| failure(operation, FailureKind::InvalidInput))?;
        let secrets = self.request_secrets(&request);
        admission.recheck(self, context).await?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|_| failure(operation, FailureKind::Transient))?;
        let mut metadata = response_metadata(&response, operation);
        sanitize_metadata(&mut metadata, &secrets);
        // Secondary throttles may omit Retry-After and retain primary budget.
        // Inspect only the bounded provider error category; never retain its text.
        if response.status() == StatusCode::FORBIDDEN
            && metadata.rate.remaining != Some(0)
            && metadata.rate.retry_after_seconds.is_none()
        {
            let throttled = decode::<dto::ErrorBody>(response, operation)
                .await
                .is_ok_and(|body| {
                    let message = Zeroizing::new(body.message.to_ascii_lowercase());
                    message.contains("secondary rate limit")
                        || message.contains("rate limit exceeded")
                });
            admission
                .observe(self, reservation, metadata.rate.clone(), throttled)
                .await?;
            admission.recheck(self, context).await?;
            return Err(ProviderFailure {
                kind: if throttled {
                    FailureKind::Throttled
                } else {
                    FailureKind::Denied
                },
                certainty: EffectCertainty::Rejected,
                metadata: Box::new(metadata),
            });
        }
        let throttled = response.status() == StatusCode::TOO_MANY_REQUESTS
            || (response.status() == StatusCode::FORBIDDEN
                && (metadata.rate.remaining == Some(0)
                    || metadata.rate.retry_after_seconds.is_some()));
        admission
            .observe(self, reservation, metadata.rate.clone(), throttled)
            .await?;
        // Revocation during an HTTP request must also stop returned data use.
        admission.recheck(self, context).await?;
        if !response.status().is_success() {
            let kind = match response.status() {
                _ if throttled => FailureKind::Throttled,
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => FailureKind::Denied,
                StatusCode::NOT_FOUND => FailureKind::Missing,
                status if status.is_server_error() => FailureKind::Transient,
                status if status.is_redirection() => FailureKind::InvalidData,
                _ => FailureKind::Permanent,
            };
            return Err(ProviderFailure {
                kind,
                certainty: EffectCertainty::Rejected,
                metadata: Box::new(metadata),
            });
        }
        let value = decode(response, operation).await?;
        admission.recheck(self, context).await?;
        Ok(Observation { value, metadata })
    }

    fn request_secrets(&self, request: &reqwest::Request) -> Vec<Zeroizing<String>> {
        let mut secrets = vec![Zeroizing::new(
            self.client_secret
                .expose_text()
                .unwrap_or_default()
                .to_owned(),
        )];
        if let Some(bearer) = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
        {
            secrets.push(Zeroizing::new(bearer.to_owned()));
        }
        if request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            == Some("application/x-www-form-urlencoded")
            && let Some(bytes) = request.body().and_then(reqwest::Body::as_bytes)
        {
            for (key, value) in url::form_urlencoded::parse(bytes) {
                if matches!(key.as_ref(), "code" | "code_verifier" | "client_secret") {
                    secrets.push(Zeroizing::new(value.into_owned()));
                }
            }
        }
        secrets
    }

    fn get(&self, path: &str, token: &str) -> reqwest::RequestBuilder {
        self.client
            .get(format!("{API}{path}"))
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", GITHUB_APP_API_VERSION)
            .bearer_auth(token)
    }

    async fn verify_inner(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        authorization: InstallationAuthorization,
    ) -> ProviderResult<InstallationSnapshot> {
        let op = Operation::GitInstallationAuthorization;
        validate_scope(context, scope, op)?;
        numeric_id(scope.namespace.as_str(), op)?;
        let admission = RequestAdmission::Installation {
            scope,
            target: &InstallationRequestTarget::VerifyInstallation,
        };
        let tokens = self
            .exchange_user_token(context, admission, &authorization)
            .await?;
        let mut result = self
            .verify_with_user_token(context, scope, &authorization, &tokens)
            .await;
        sanitize_result(&mut result, &[&tokens.access, &tokens.refresh]);
        result
    }

    async fn verify_with_user_token(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        authorization: &InstallationAuthorization,
        tokens: &UserTokens,
    ) -> ProviderResult<InstallationSnapshot> {
        let op = Operation::GitInstallationAuthorization;
        let id = numeric_id(scope.namespace.as_str(), op)?;
        let user_token = &tokens.access;
        let user: dto::User = self
            .request(context, scope, self.get("user", user_token), op)
            .await?
            .value;
        if user.id != authorization.expected_actor.get() {
            return Err(failure(op, FailureKind::Denied));
        }
        let installation = self
            .accessible_installation(context, scope, id, user_token)
            .await?;
        if installation.app_id != self.app_id
            || installation.account.id <= 0
            || installation.repository_selection != "selected"
            || installation.suspended_at.is_some()
        {
            return Err(failure(op, FailureKind::Denied));
        }
        let permissions = normalize_permissions(&installation.permissions, op)?;
        let secrets = [
            user_token.as_str(),
            tokens.refresh.as_str(),
            self.client_secret
                .expose_text()
                .map_err(|_| failure(op, FailureKind::Permanent))?,
            authorization
                .code
                .expose_text()
                .map_err(|_| failure(op, FailureKind::InvalidInput))?,
            authorization
                .pkce_verifier
                .expose_text()
                .map_err(|_| failure(op, FailureKind::InvalidInput))?,
        ];
        let account_name = safe_text(installation.account.login, &secrets, op)?;
        let mut repositories = Vec::new();
        let mut seen = BTreeSet::new();
        let mut expected_count = None;
        let mut metadata = metadata(op);
        for page in 1..=MAX_ITEMS / PAGE_SIZE {
            let result: Observation<dto::Repositories> = self
                .request(
                    context,
                    scope,
                    self.get(
                        &format!(
                            "user/installations/{id}/repositories?per_page={PAGE_SIZE}&page={page}"
                        ),
                        user_token,
                    ),
                    op,
                )
                .await?;
            metadata = result.metadata;
            validate_page(
                result.value.total_count,
                result.value.repositories.len(),
                seen.len(),
                &mut expected_count,
                op,
            )?;
            for repo in result.value.repositories {
                if repo.owner.id != installation.account.id || !seen.insert(repo.id) {
                    return Err(failure(op, FailureKind::InvalidData));
                }
                let actor_can_administer = repo.permissions.as_ref().is_some_and(|p| p.admin);
                repositories.push(RepositorySelection {
                    repository: normalize_repository(repo, scope, &secrets, op)?,
                    actor_can_administer,
                });
            }
            if seen.len() == result.value.total_count {
                break;
            }
        }
        if seen.len() != expected_count.unwrap_or_default() {
            return Err(failure(op, FailureKind::InvalidData));
        }
        repositories.sort_by(|a, b| a.repository.resource.id.cmp(&b.repository.resource.id));
        Ok(Observation {
            value: InstallationSnapshot {
                scope: scope.clone(),
                account_id: external_id(installation.account.id, op)?,
                account_name,
                permissions,
                repositories,
            },
            metadata,
        })
    }

    async fn exchange_user_token(
        &self,
        context: TenantContext,
        admission: RequestAdmission<'_>,
        authorization: &InstallationAuthorization,
    ) -> Result<UserTokens, ProviderFailure> {
        let op = Operation::GitInstallationAuthorization;
        let code = authorization
            .code
            .expose_text()
            .map_err(|_| failure(op, FailureKind::InvalidInput))?;
        let verifier = authorization
            .pkce_verifier
            .expose_text()
            .map_err(|_| failure(op, FailureKind::InvalidInput))?;
        if code.is_empty()
            || code.len() > 1024
            || !valid_pkce(verifier)
            || !valid_callback(&authorization.callback_url)
        {
            return Err(failure(op, FailureKind::InvalidInput));
        }
        let secret = self
            .client_secret
            .expose_text()
            .map_err(|_| failure(op, FailureKind::Permanent))?;
        let exchange = self
            .client
            .post(TOKEN)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", secret),
                ("code", code),
                ("redirect_uri", authorization.callback_url.as_str()),
                ("code_verifier", verifier),
            ]);
        let mut token: dto::UserToken = self
            .send_request(context, admission, exchange, op)
            .await?
            .value;
        if !token.token_type.eq_ignore_ascii_case("bearer")
            || !token.scope.is_empty()
            || !valid_token(token.access_token.as_bytes())
        {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let user_token = Zeroizing::new(core::mem::take(&mut token.access_token));
        let refresh = Zeroizing::new(token.refresh_token.take().unwrap_or_default());
        drop(token);
        Ok(UserTokens {
            access: user_token,
            refresh,
        })
    }

    async fn accessible_installation(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        id: i64,
        token: &str,
    ) -> Result<dto::Installation, ProviderFailure> {
        self.accessible_installations(
            context,
            RequestAdmission::Installation {
                scope,
                target: &InstallationRequestTarget::VerifyInstallation,
            },
            token,
        )
        .await?
        .into_iter()
        .find(|installation| installation.id == id)
        .ok_or_else(|| failure(Operation::GitInstallationAuthorization, FailureKind::Denied))
    }

    async fn accessible_installations(
        &self,
        context: TenantContext,
        admission: RequestAdmission<'_>,
        token: &str,
    ) -> Result<Vec<dto::Installation>, ProviderFailure> {
        let op = Operation::GitInstallationAuthorization;
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        let mut expected_count = None;
        for page in 1..=MAX_ITEMS / PAGE_SIZE {
            let result: dto::Installations = self
                .send_request(
                    context,
                    admission,
                    self.get(
                        &format!("user/installations?per_page={PAGE_SIZE}&page={page}"),
                        token,
                    ),
                    op,
                )
                .await?
                .value;
            validate_page(
                result.total_count,
                result.installations.len(),
                seen.len(),
                &mut expected_count,
                op,
            )?;
            for installation in result.installations {
                if installation.id <= 0 || !seen.insert(installation.id) {
                    return Err(failure(op, FailureKind::InvalidData));
                }
                found.push(installation);
            }
            if seen.len() == result.total_count {
                break;
            }
        }
        if seen.len() != expected_count.unwrap_or_default() {
            return Err(failure(op, FailureKind::InvalidData));
        }
        Ok(found)
    }

    async fn inspect_inner(
        &self,
        context: TenantContext,
        resource: &Resource,
    ) -> ProviderResult<RepositoryInspection> {
        let op = Operation::GitInstallationRead;
        validate_scope(context, &resource.scope, op)?;
        let installation_id = numeric_id(resource.scope.namespace.as_str(), op)?;
        let repository_id = numeric_id(resource.id.as_str(), op)?;
        let now = self.clock.now().as_offset_datetime().unix_timestamp();
        let jwt = self.signer.jwt(now)?;
        let installation: dto::Installation = self
            .repository_request(
                context,
                resource,
                self.get(&format!("app/installations/{installation_id}"), &jwt),
            )
            .await?
            .value;
        if installation.id != installation_id
            || installation.app_id != self.app_id
            || installation.repository_selection != "selected"
            || installation.suspended_at.is_some()
        {
            return Err(failure(op, FailureKind::Denied));
        }
        let permissions =
            permission_payload(RepositoryAccessOperation::InspectMetadata.permissions());
        let payload = serde_json::to_vec(&TokenRequest {
            repository_ids: [repository_id],
            permissions: &permissions,
        })
        .map_err(|_| failure(op, FailureKind::Permanent))?;
        let mint = self
            .client
            .post(format!(
                "{API}app/installations/{installation_id}/access_tokens"
            ))
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-GitHub-Api-Version", GITHUB_APP_API_VERSION)
            .bearer_auth(jwt.as_str())
            .body(payload);
        let mut token: dto::InstallationToken = self
            .repository_request(context, resource, mint)
            .await?
            .value;
        let expiry: UtcTimestamp = token
            .expires_at
            .parse()
            .map_err(|_| failure(op, FailureKind::InvalidData))?;
        let remaining = expiry.as_offset_datetime().unix_timestamp()
            - self.clock.now().as_offset_datetime().unix_timestamp();
        if !valid_token(token.token.as_bytes())
            || token.repository_selection != "selected"
            || token.repositories.len() != 1
            || token.repositories[0].id != repository_id
            || token.permissions != permissions
            || !(1..=3600).contains(&remaining)
        {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let token = Zeroizing::new(core::mem::take(&mut token.token));
        let mut result: Observation<dto::Repositories> = self
            .repository_request(
                context,
                resource,
                self.get("installation/repositories?per_page=100&page=1", &token),
            )
            .await?;
        if result.value.total_count != 1 || result.value.repositories.len() != 1 {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let repository = result.value.repositories.remove(0);
        if repository.id != repository_id || repository.owner.id != installation.account.id {
            return Err(failure(op, FailureKind::InvalidData));
        }
        Ok(Observation {
            value: RepositoryInspection {
                // Metadata cannot prove that the configured branch exists.
                initialized: None,
                repository: normalize_repository(
                    repository,
                    &resource.scope,
                    &[
                        token.as_str(),
                        jwt.as_str(),
                        self.client_secret.expose_text().unwrap_or_default(),
                    ],
                    op,
                )?,
                permissions: normalize_permissions(&installation.permissions, op)?,
            },
            metadata: result.metadata,
        })
    }
}

struct UserTokens {
    access: Zeroizing<String>,
    refresh: Zeroizing<String>,
}

#[derive(serde::Serialize)]
struct TokenRequest<'a> {
    repository_ids: [i64; 1],
    permissions: &'a BTreeMap<String, String>,
}

impl GitInstallationProvider for GitHubAppAdapter {
    fn installation_authorization_url(
        &self,
        state: &ProtocolSecret,
        pkce_challenge: &str,
        callback_url: &str,
    ) -> Result<String, ProviderFailure> {
        let op = Operation::GitInstallationAuthorization;
        let state = state
            .expose_text()
            .map_err(|_| failure(op, FailureKind::InvalidInput))?;
        if state.len() != 43
            || URL_SAFE_NO_PAD.decode(state).map_or(true, |value| {
                value.len() != 32 || URL_SAFE_NO_PAD.encode(value) != state
            })
            || pkce_challenge.len() != 43
            || URL_SAFE_NO_PAD.decode(pkce_challenge).map_or(true, |v| {
                v.len() != 32 || URL_SAFE_NO_PAD.encode(v) != pkce_challenge
            })
            || !valid_callback(callback_url)
        {
            return Err(failure(op, FailureKind::InvalidInput));
        }
        let mut url = Url::parse(AUTHORIZE).map_err(|_| failure(op, FailureKind::Permanent))?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", callback_url)
            .append_pair("state", state)
            .append_pair("code_challenge", pkce_challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }

    fn discover_installations<'a>(
        &'a self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
        authorization: InstallationAuthorization,
        access: &'a dyn GitInstallationDiscoveryAccess,
    ) -> BoxFuture<'a, ProviderResult<Vec<InstallationCandidate>>> {
        Box::pin(async move {
            tokio::time::timeout(
                Duration::from_secs(30),
                self.discover_installations_inner(context, scope, authorization, access),
            )
            .await
            .map_err(|_| {
                failure(
                    Operation::GitInstallationAuthorization,
                    FailureKind::Transient,
                )
            })?
        })
    }

    fn verify_installation<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        authorization: InstallationAuthorization,
    ) -> BoxFuture<'a, ProviderResult<InstallationSnapshot>> {
        Box::pin(async move {
            let secrets = [
                Zeroizing::new(
                    authorization
                        .code
                        .expose_text()
                        .unwrap_or_default()
                        .to_owned(),
                ),
                Zeroizing::new(
                    authorization
                        .pkce_verifier
                        .expose_text()
                        .unwrap_or_default()
                        .to_owned(),
                ),
            ];
            let mut result = tokio::time::timeout(
                Duration::from_secs(30),
                self.verify_inner(context, scope, authorization),
            )
            .await
            .map_err(|_| {
                failure(
                    Operation::GitInstallationAuthorization,
                    FailureKind::Transient,
                )
            })?;
            match &mut result {
                Ok(observation) => sanitize_metadata(&mut observation.metadata, &secrets),
                Err(error) => sanitize_metadata(&mut error.metadata, &secrets),
            }
            result
        })
    }

    fn inspect_repository<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<RepositoryInspection>> {
        Box::pin(async move {
            tokio::time::timeout(
                Duration::from_secs(30),
                self.inspect_inner(context, repository),
            )
            .await
            .map_err(|_| failure(Operation::GitInstallationRead, FailureKind::Transient))?
        })
    }
}

fn permission_name(permission: RepositoryPermission) -> &'static str {
    match permission {
        RepositoryPermission::Metadata => "metadata",
        RepositoryPermission::Contents => "contents",
        RepositoryPermission::PullRequests => "pull_requests",
        RepositoryPermission::Issues => "issues",
        RepositoryPermission::Checks => "checks",
        RepositoryPermission::CommitStatuses => "statuses",
        RepositoryPermission::Actions => "actions",
        RepositoryPermission::Workflows => "workflows",
    }
}
fn permission_payload(permissions: &[PermissionRequirement]) -> BTreeMap<String, String> {
    permissions
        .iter()
        .map(|p| {
            (
                permission_name(p.permission).to_owned(),
                match p.level {
                    PermissionLevel::Read => "read",
                    PermissionLevel::Write => "write",
                }
                .to_owned(),
            )
        })
        .collect()
}
fn normalize_permissions(
    values: &BTreeMap<String, String>,
    op: Operation,
) -> Result<Vec<PermissionRequirement>, ProviderFailure> {
    let mut result = Vec::new();
    for permission in linex_application::git_connections::APP_PERMISSIONS {
        if let Some(value) = values.get(permission_name(permission.permission)) {
            let level = match value.as_str() {
                "read" => PermissionLevel::Read,
                "write" => PermissionLevel::Write,
                _ => return Err(failure(op, FailureKind::InvalidData)),
            };
            result.push(PermissionRequirement {
                level,
                ..permission
            });
        }
    }
    Ok(result)
}
fn normalize_repository(
    repo: dto::Repo,
    scope: &ResourceScope,
    secrets: &[&str],
    op: Operation,
) -> Result<InstalledRepository, ProviderFailure> {
    if repo.owner.id <= 0 || repo.full_name.len() > 256 || repo.full_name.split('/').count() != 2 {
        return Err(failure(op, FailureKind::InvalidData));
    }
    let default_ref = repo
        .default_branch
        .map(|branch| {
            safe_text(branch.clone(), secrets, op)?;
            RefName::new(branch).map_err(|_| failure(op, FailureKind::InvalidData))
        })
        .transpose()?;
    Ok(InstalledRepository {
        resource: Resource {
            scope: scope.clone(),
            id: external_id(repo.id, op)?,
        },
        default_ref,
        display_name: safe_text(repo.full_name, secrets, op)?,
        archived: repo.archived,
        disabled: repo.disabled,
    })
}
fn safe_text(
    value: String,
    secrets: &[&str],
    op: Operation,
) -> Result<UntrustedText, ProviderFailure> {
    if value.is_empty()
        || value.len() > 256
        || value.chars().any(char::is_control)
        || secrets.iter().any(|s| !s.is_empty() && value.contains(s))
    {
        return Err(failure(op, FailureKind::InvalidData));
    }
    UntrustedText::new(value).map_err(|_| failure(op, FailureKind::InvalidData))
}
fn numeric_id(value: &str, op: Operation) -> Result<i64, ProviderFailure> {
    let id: i64 = value
        .parse()
        .map_err(|_| failure(op, FailureKind::InvalidInput))?;
    if id <= 0 || id.to_string() != value {
        return Err(failure(op, FailureKind::InvalidInput));
    }
    Ok(id)
}
fn external_id(value: i64, op: Operation) -> Result<ExternalId, ProviderFailure> {
    if value <= 0 {
        return Err(failure(op, FailureKind::InvalidData));
    }
    ExternalId::new(value.to_string()).map_err(|_| failure(op, FailureKind::InvalidData))
}
fn valid_token(value: &[u8]) -> bool {
    !value.is_empty() && value.len() <= 16_384 && value.iter().all(u8::is_ascii_graphic)
}
fn validate_credentials(
    client_id: &str,
    client_secret: &ProtocolSecret,
) -> Result<(), ProviderFailure> {
    if client_id.is_empty()
        || client_id.len() > 255
        || !client_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        || !valid_token(client_secret.expose())
    {
        return Err(failure(
            Operation::GitInstallationAuthorization,
            FailureKind::InvalidInput,
        ));
    }
    Ok(())
}
fn valid_pkce(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}
fn valid_callback(value: &str) -> bool {
    Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "https" | "http")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && (url.scheme() == "https"
                || matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
    })
}
fn validate_scope(
    context: TenantContext,
    scope: &ResourceScope,
    op: Operation,
) -> Result<(), ProviderFailure> {
    if context.organization_id() != scope.organization_id {
        return Err(failure(op, FailureKind::Denied));
    }
    numeric_id(scope.namespace.as_str(), op).map(|_| ())
}
fn validate_page(
    total: usize,
    count: usize,
    seen: usize,
    expected: &mut Option<usize>,
    op: Operation,
) -> Result<(), ProviderFailure> {
    if total > MAX_ITEMS
        || count > PAGE_SIZE
        || seen.saturating_add(count) > total
        || expected.is_some_and(|old| old != total)
        || (seen + count < total && count != PAGE_SIZE)
    {
        return Err(failure(op, FailureKind::InvalidData));
    }
    *expected = Some(total);
    Ok(())
}
fn metadata(operation: Operation) -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Git,
        operation,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: VersionLabel::new(GITHUB_APP_API_VERSION).ok(),
        observed_version: None,
        rate: RateObservation::default(),
    }
}
fn failure(operation: Operation, kind: FailureKind) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(operation)),
    }
}
fn response_metadata(response: &Response, op: Operation) -> ProviderMetadata {
    let mut result = metadata(op);
    let text = |name| response.headers().get(name).and_then(|v| v.to_str().ok());
    result.request_id = text("x-github-request-id").and_then(|v| ExternalId::new(v).ok());
    result.observed_version =
        text("x-github-api-version-selected").and_then(|v| VersionLabel::new(v).ok());
    result.rate.remaining = text("x-ratelimit-remaining").and_then(|v| v.parse().ok());
    result.rate.retry_after_seconds = text("retry-after").and_then(|v| v.parse().ok());
    result.rate.reset_at = text("x-ratelimit-reset")
        .and_then(|v| v.parse::<i64>().ok())
        .and_then(|seconds| seconds.checked_mul(1_000_000))
        .and_then(|micros| UtcTimestamp::from_unix_timestamp_micros(micros).ok());
    result
}

fn sanitize_result<T>(result: &mut ProviderResult<T>, secrets: &[&Zeroizing<String>]) {
    let secrets: Vec<_> = secrets
        .iter()
        .map(|secret| Zeroizing::new(secret.as_str().to_owned()))
        .collect();
    match result {
        Ok(observation) => sanitize_metadata(&mut observation.metadata, &secrets),
        Err(error) => sanitize_metadata(&mut error.metadata, &secrets),
    }
}

fn sanitize_metadata(metadata: &mut ProviderMetadata, secrets: &[Zeroizing<String>]) {
    let leaks = |value: &str| {
        secrets
            .iter()
            .any(|secret| !secret.is_empty() && value.contains(secret.as_str()))
    };
    for field in [
        &mut metadata.request_id,
        &mut metadata.delivery_id,
        &mut metadata.action_id,
    ] {
        if field.as_ref().is_some_and(|value| leaks(value.as_str())) {
            *field = None;
        }
    }
    if metadata
        .observed_version
        .as_ref()
        .is_some_and(|value| leaks(value.as_str()))
    {
        metadata.observed_version = None;
    }
}
async fn decode<T: DeserializeOwned>(
    mut response: Response,
    op: Operation,
) -> Result<T, ProviderFailure> {
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim();
    if content_type != "application/json" && !content_type.ends_with("+json")
        || response
            .content_length()
            .is_some_and(|n| n > MAX_BODY as u64)
    {
        return Err(failure(op, FailureKind::InvalidData));
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| failure(op, FailureKind::Transient))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err(failure(op, FailureKind::InvalidData));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| failure(op, FailureKind::InvalidData))
}
