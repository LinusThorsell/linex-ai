//! Write-only project secrets, opaque routing and authenticated setup receipts.
//! No event is acknowledged as ingested in this package.
use crate::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, PlatformAdminContext, ProtocolSecret,
    TenancyFailure,
    connections::EncryptedCredential,
    ports::providers::{ExternalId, TicketDeliveryObservation},
};
use linex_domain::{
    AdministrativeReason, CredentialVersionId, OrganizationId, ProjectId, Revision,
    SettingsRevisionId, UtcTimestamp,
};

#[derive(Clone, Eq, PartialEq)]
pub struct CallbackLocator([u8; 32]);
impl CallbackLocator {
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
    #[must_use]
    pub const fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
impl std::fmt::Debug for CallbackLocator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallbackLocator(<redacted>)")
    }
}
#[derive(Clone, Debug)]
pub struct ProjectWebhookConfiguration {
    pub project_revision: Revision,
    pub locator: Option<CallbackLocator>,
    pub secret_number: Option<Revision>,
    pub replaced_at: Option<UtcTimestamp>,
    pub last_authenticated_at: Option<UtcTimestamp>,
}
pub struct ReplaceProjectWebhook {
    pub expected: Revision,
    pub version_id: CredentialVersionId,
    pub envelope: EncryptedCredential,
    pub initial_locator: CallbackLocator,
}
pub trait ProjectWebhookRepository: Send + Sync {
    fn webhook(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>>;
    fn replace_webhook(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: ReplaceProjectWebhook,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>>;
}
pub trait PlatformProjectWebhookRepository: Send + Sync {
    fn webhook_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>>;
    fn replace_webhook_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: ReplaceProjectWebhook,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>>;
}

/// Routing authorizes only internal encrypted-key lookup for verification. This
/// snapshot cannot authorize a write until a verifier authenticates raw bytes.
#[derive(Clone, Debug)]
pub struct WebhookVerificationSnapshot {
    pub organization_id: OrganizationId,
    pub project_id: ProjectId,
    pub project_revision: Revision,
    pub settings_id: Option<SettingsRevisionId>,
    pub secret_version: CredentialVersionId,
    pub encrypted: EncryptedCredential,
    pub plane_connection_id: linex_domain::ProviderConnectionId,
    pub plane_connection_revision: Revision,
    pub plane_project_id: ExternalId,
    pub locator_hash: [u8; 32],
}
/// Only the application verification function can construct this proof. An
/// unsigned browser assertion cannot become a persisted authenticated receipt.
pub struct VerifiedSetupDelivery {
    snapshot: WebhookVerificationSnapshot,
    observation: TicketDeliveryObservation,
}
impl VerifiedSetupDelivery {
    #[must_use]
    pub fn snapshot(&self) -> &WebhookVerificationSnapshot {
        &self.snapshot
    }
    #[must_use]
    pub fn observation(&self) -> &TicketDeliveryObservation {
        &self.observation
    }
}
pub trait ProjectWebhookIngressRepository: Send + Sync {
    fn lookup(
        &self,
        locator_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<Option<WebhookVerificationSnapshot>, TenancyFailure>>;
    /// Current secret, project, settings and connection mapping must still match
    /// under locked authoritative state; stale results are rejected, not retied.
    fn record_authenticated(
        &self,
        delivery: VerifiedSetupDelivery,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}
/// # Errors
/// Returns only a generic invalid observation. The HTTP callback still returns
/// 503 after this succeeds until durable M4.2 ingestion is installed.
pub fn verify_delivery(
    snapshot: WebhookVerificationSnapshot,
    encryption: &dyn crate::connections::CredentialEncryption,
    verifier: &dyn crate::ports::providers::TicketSetupWebhookVerifier,
    request: WebhookProbe<'_>,
) -> Result<VerifiedSetupDelivery, TenancyFailure> {
    let binding = super::service::webhook_secret_binding(
        snapshot.organization_id,
        snapshot.project_id,
        snapshot.secret_version,
    );
    let secret: ProtocolSecret = encryption
        .decrypt(binding, &snapshot.encrypted)
        .map_err(|_| TenancyFailure::Unavailable)?;
    let observation = verifier
        .verify_setup_delivery(
            &secret,
            request.delivery_id,
            request.event,
            request.signature,
            request.body,
            &snapshot.plane_project_id,
        )
        .map_err(|_| TenancyFailure::Forbidden)?;
    Ok(VerifiedSetupDelivery {
        snapshot,
        observation,
    })
}
#[derive(Clone, Copy)]
pub struct WebhookProbe<'a> {
    pub delivery_id: &'a str,
    pub event: &'a str,
    pub signature: &'a str,
    pub body: &'a [u8],
}

pub struct ProjectWebhookService {
    pub repository: std::sync::Arc<dyn ProjectWebhookIngressRepository>,
    pub encryption: std::sync::Arc<dyn crate::connections::CredentialEncryption>,
    pub verifier: std::sync::Arc<dyn crate::ports::providers::TicketSetupWebhookVerifier>,
}
impl ProjectWebhookService {
    /// # Errors
    /// Unknown routing, failed authentication and stale observations fail closed.
    /// Success records authentication only; transport MUST still return 503.
    pub async fn observe(
        &self,
        locator_hash: [u8; 32],
        probe: WebhookProbe<'_>,
    ) -> Result<(), TenancyFailure> {
        let snapshot = self
            .repository
            .lookup(locator_hash)
            .await?
            .ok_or(TenancyFailure::Forbidden)?;
        let proof = verify_delivery(
            snapshot,
            self.encryption.as_ref(),
            self.verifier.as_ref(),
            probe,
        )?;
        self.repository.record_authenticated(proof).await
    }
}
