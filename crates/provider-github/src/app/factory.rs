use super::{GitHubAppAdapter, signing::AppSigner};
use linex_application::{
    Clock, ProtocolSecret,
    git_connections::service::GitInstallationFactory,
    ports::providers::{GitInstallationAccess, GitInstallationProvider, ProviderFailure},
};
use std::sync::Arc;

/// Platform configuration only. A fresh application-owned access gate is
/// required before an adapter can issue any tenant request.
pub struct GitHubAppFactory {
    app_id: u64,
    client_id: String,
    client_secret: ProtocolSecret,
    private_key: ProtocolSecret,
    clock: Arc<dyn Clock>,
}
impl core::fmt::Debug for GitHubAppFactory {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GitHubAppFactory(<redacted>)")
    }
}
impl GitHubAppFactory {
    /// Conservative documented minimum, outside domain policy. Provider headers
    /// remain authoritative for reset and throttling observations.
    /// # Panics
    /// Only if the compile-time default violates the shared policy bounds.
    #[must_use]
    pub fn default_rate_policy() -> linex_application::connections::limiter::RatePolicy {
        linex_application::connections::limiter::RatePolicy::new(5000, 3, 3600)
            .expect("bounded GitHub rate default")
    }
    /// # Errors
    /// Rejects incomplete credentials or invalid RSA key before service startup.
    pub fn new(
        app_id: u64,
        client_id: String,
        client_secret: ProtocolSecret,
        private_key: ProtocolSecret,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ProviderFailure> {
        super::validate_credentials(&client_id, &client_secret)?;
        AppSigner::new(app_id, &private_key)?;
        Ok(Self {
            app_id,
            client_id,
            client_secret,
            private_key,
            clock,
        })
    }
}
impl GitInstallationFactory for GitHubAppFactory {
    fn create(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitInstallationProvider>, ProviderFailure> {
        GitHubAppAdapter::new(
            self.app_id,
            self.client_id.clone(),
            ProtocolSecret::new(self.client_secret.expose().to_vec()),
            &self.private_key,
            access,
            self.clock.clone(),
        )
        .map(|adapter| Arc::new(adapter) as Arc<dyn GitInstallationProvider>)
    }
}
impl linex_application::ports::providers::GitSetupFactory for GitHubAppFactory {
    fn create_setup(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn linex_application::ports::providers::GitSetupProvider>, ProviderFailure>
    {
        GitHubAppAdapter::new(
            self.app_id,
            self.client_id.clone(),
            ProtocolSecret::new(self.client_secret.expose().to_vec()),
            &self.private_key,
            access,
            self.clock.clone(),
        )
        .map(|adapter| {
            Arc::new(adapter) as Arc<dyn linex_application::ports::providers::GitSetupProvider>
        })
    }
}
