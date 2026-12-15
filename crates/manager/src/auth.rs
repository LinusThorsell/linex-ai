//! OAuth application composition and cryptographic protocol helpers.

use std::{collections::BTreeSet, fmt::Write as _, sync::Arc};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthFailure, AuthenticatedIdentityRepository, CurrentSessionInvalidator,
    ExternalIdentityProvider, IdentityBootstrapRepository, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletionStore, PlatformGlobalAdministrationRepository,
    PlatformOrganizationAdministrationRepository, PlatformProjectAuthorizationRepository,
    PlatformProjectRoleRepository, PreAuthRateLimiter, ProjectAuthorizationRepository,
    ProjectProjectionRepository, ProjectRoleRepository, ProtocolSecret, SecureRandom,
    SessionAuthenticator, TenantOrganizationRepository, UserSelfTenancyRepository,
};
use sha2::{Digest, Sha256};

use crate::config::SessionConfig;

#[derive(Clone)]
pub struct AuthState {
    pub secrets: Option<crate::http::secrets::SecretsApi>,
    pub codex_credentials: Option<crate::http::codex_credentials::CodexApi>,
    pub tasks: Option<crate::http::tasks::TaskApi>,
    pub project_setup: Option<crate::http::project_setup::ProjectSetupState>,
    pub project_settings:
        Option<Arc<dyn linex_application::project_settings::ProjectSettingsRepository>>,
    pub platform_project_settings:
        Option<Arc<dyn linex_application::project_settings::PlatformProjectSettingsRepository>>,
    pub projects: Option<Arc<dyn linex_application::projects::ProjectRepository>>,
    pub platform_projects: Option<Arc<dyn linex_application::projects::PlatformProjectRepository>>,
    pub plane_connections: Option<Arc<linex_application::connections::service::ConnectionService>>,
    pub github_connections:
        Option<Arc<linex_application::git_connections::service::GitConnectionService>>,
    pub github_discovery:
        Option<Arc<linex_application::git_connections::discovery::GitDiscoveryService>>,
    pub github_repository:
        Option<Arc<dyn linex_application::git_connections::state::GitConnectionRepository>>,
    pub attempts: Arc<dyn OAuthAttemptStore>,
    pub callback_finalizer: Arc<dyn OAuthCallbackFinalizer>,
    pub completions: Arc<dyn OAuthCompletionStore>,
    pub identity_bootstrap: Arc<dyn IdentityBootstrapRepository>,
    pub authenticated_identities: Arc<dyn AuthenticatedIdentityRepository>,
    pub sessions: Arc<dyn SessionAuthenticator>,
    pub current_session_invalidator: Arc<dyn CurrentSessionInvalidator>,
    pub user_self_tenancy: Option<Arc<dyn UserSelfTenancyRepository>>,
    pub tenant_organizations: Option<Arc<dyn TenantOrganizationRepository>>,
    pub platform_global_administration: Option<Arc<dyn PlatformGlobalAdministrationRepository>>,
    pub platform_organization_administration:
        Option<Arc<dyn PlatformOrganizationAdministrationRepository>>,
    pub project_authorization: Option<Arc<dyn ProjectAuthorizationRepository>>,
    pub platform_project_authorization: Option<Arc<dyn PlatformProjectAuthorizationRepository>>,
    pub project_roles: Option<Arc<dyn ProjectRoleRepository>>,
    pub platform_project_roles: Option<Arc<dyn PlatformProjectRoleRepository>>,
    pub project_projections: Option<Arc<dyn ProjectProjectionRepository>>,
    pub rate_limiter: Arc<dyn PreAuthRateLimiter>,
    pub provider: Arc<dyn ExternalIdentityProvider>,
    pub random: Arc<dyn SecureRandom>,
    pub callback_url: String,
    pub ui_completion_url: String,
    pub ui_origin: String,
    pub session_cookie_name: String,
    pub session_cookie_secure: bool,
    pub platform_admin_github_ids: Arc<BTreeSet<i64>>,
    pub platform_admin_allowlist_fingerprint: Arc<str>,
}

impl std::fmt::Debug for AuthState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthState")
            .field("callback_url", &self.callback_url)
            .field("ui_completion_url", &self.ui_completion_url)
            .field("session_cookie_name", &self.session_cookie_name)
            .finish_non_exhaustive()
    }
}

impl AuthState {
    /// Composes the provider-neutral authentication ports for HTTP use.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::Internal`] when a configured platform
    /// administrator ID cannot be represented by the persisted identity type.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        persistence: Arc<linex_persistence_postgres::PostgresPersistence>,
        provider: Arc<dyn ExternalIdentityProvider>,
        callback_url: String,
        ui_completion_url: String,
        ui_origin: String,
        session: &SessionConfig,
        platform_admin_github_ids: &[i64],
    ) -> Result<Self, AuthFailure> {
        let admin_ids = platform_admin_github_ids
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        let mut canonical = b"linex-platform-admin-allowlist-v1\n".to_vec();
        for id in &admin_ids {
            canonical.extend_from_slice(id.to_string().as_bytes());
            canonical.push(b'\n');
        }
        let mut fingerprint = String::with_capacity(64);
        for byte in Sha256::digest(canonical) {
            let _ = write!(&mut fingerprint, "{byte:02x}");
        }
        Ok(Self {
            codex_credentials: None,
            secrets: None,
            tasks: None,
            project_setup: None,
            project_settings: Some(persistence.clone()),
            platform_project_settings: Some(persistence.clone()),
            projects: Some(persistence.clone()),
            platform_projects: Some(persistence.clone()),
            plane_connections: None,
            github_connections: None,
            github_discovery: None,
            github_repository: Some(persistence.clone()),
            attempts: persistence.clone(),
            callback_finalizer: persistence.clone(),
            completions: persistence.clone(),
            identity_bootstrap: persistence.clone(),
            authenticated_identities: persistence.clone(),
            sessions: persistence.clone(),
            current_session_invalidator: persistence.clone(),
            user_self_tenancy: Some(persistence.clone()),
            tenant_organizations: Some(persistence.clone()),
            platform_global_administration: Some(persistence.clone()),
            platform_organization_administration: Some(persistence.clone()),
            project_authorization: Some(persistence.clone()),
            platform_project_authorization: Some(persistence.clone()),
            project_roles: Some(persistence.clone()),
            platform_project_roles: Some(persistence.clone()),
            project_projections: Some(persistence.clone()),
            rate_limiter: persistence,
            provider,
            random: Arc::new(OsSecureRandom),
            callback_url,
            ui_completion_url,
            ui_origin,
            session_cookie_name: session.cookie_name.clone(),
            session_cookie_secure: session.cookie_secure,
            platform_admin_github_ids: Arc::new(admin_ids),
            platform_admin_allowlist_fingerprint: Arc::from(fingerprint),
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OsSecureRandom;

impl SecureRandom for OsSecureRandom {
    fn bytes(&self, length: usize) -> Result<ProtocolSecret, AuthFailure> {
        if !(1..=128).contains(&length) {
            return Err(AuthFailure::Internal);
        }
        let mut value = vec![0_u8; length];
        getrandom::fill(&mut value).map_err(|_| AuthFailure::Internal)?;
        Ok(ProtocolSecret::new(value))
    }
}

#[must_use]
pub fn hash_secret(domain: &[u8], secret: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(domain);
    digest.update([0]);
    digest.update(secret);
    digest.finalize().into()
}

#[must_use]
pub fn encode_secret(secret: &ProtocolSecret) -> ProtocolSecret {
    ProtocolSecret::new(URL_SAFE_NO_PAD.encode(secret.expose()).into_bytes())
}

#[must_use]
pub fn pkce_challenge(verifier: &ProtocolSecret) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose()))
}

/// Decodes a canonical 32-byte base64url cookie value.
///
/// # Errors
///
/// Returns [`AuthFailure::InvalidFlow`] for malformed encoding or any decoded
/// length other than 32 bytes.
pub fn decode_cookie_secret(value: &str) -> Result<ProtocolSecret, AuthFailure> {
    if value.len() != 43
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AuthFailure::InvalidFlow);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| AuthFailure::InvalidFlow)?;
    if bytes.len() != 32 || URL_SAFE_NO_PAD.encode(&bytes) != value {
        return Err(AuthFailure::InvalidFlow);
    }
    Ok(ProtocolSecret::new(bytes))
}
