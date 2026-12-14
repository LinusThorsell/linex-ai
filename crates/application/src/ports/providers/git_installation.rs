//! Installation discovery and inspection. Provider credentials never cross here.
use super::{
    ExternalId, ProviderResult, RateObservation, RefName, Resource, ResourceScope, UntrustedText,
};
use crate::{
    BoxFuture, ProtocolSecret, TenantContext, connections::limiter::Reservation,
    git_connections::PermissionRequirement,
};
use linex_domain::{ConnectionOperationId, GitHubUserId, OrganizationId};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledRepository {
    pub resource: Resource,
    pub default_ref: Option<RefName>,
    pub display_name: UntrustedText,
    pub archived: bool,
    pub disabled: bool,
}

/// Complete snapshot of repositories accessible to the verified connecting
/// actor. This never claims to enumerate every repository in the account.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallationSnapshot {
    pub scope: ResourceScope,
    pub account_id: ExternalId,
    pub account_name: UntrustedText,
    pub permissions: Vec<PermissionRequirement>,
    pub repositories: Vec<RepositorySelection>,
}

/// Actor authority observed through App user authorization, distinct from the
/// App's repository grant. Metadata-only installation checks cannot supply it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositorySelection {
    pub repository: InstalledRepository,
    pub actor_can_administer: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryInspection {
    /// Explicit commit/branch existence observation. Metadata branch names do
    /// not establish initialization; `None` means it has not been observed.
    pub initialized: Option<bool>,
    pub repository: InstalledRepository,
    pub permissions: Vec<PermissionRequirement>,
}

pub struct InstallationAuthorization {
    pub expected_actor: GitHubUserId,
    pub code: ProtocolSecret,
    pub pkce_verifier: ProtocolSecret,
    pub callback_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstallationRequestTarget {
    VerifyInstallation,
    InspectRepository(ExternalId),
    InspectSetupRepository(ExternalId),
}

/// Fresh authority/budget admission for *each* outbound request, including code
/// exchange, pagination and token minting. Implementations pin durable attempt
/// or operation/fence state; matching routing IDs are insufficient.
pub trait GitInstallationAccess: Send + Sync {
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<Reservation, super::ProviderFailure>>;
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), super::ProviderFailure>>;
    fn observe(
        &self,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), super::ProviderFailure>>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstallationDiscoveryScope {
    pub organization_id: OrganizationId,
    pub attempt_id: ConnectionOperationId,
    pub app_id: u64,
    pub actor: GitHubUserId,
}

/// A candidate carries display metadata and a routing ID, never a repository grant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallationCandidate {
    pub installation_id: ExternalId,
    pub account_name: UntrustedText,
}

/// The gate for a single discovery attempt where no installation is selected.
/// It uses the same App-user rate budget as a targeted authorization.
pub trait GitInstallationDiscoveryAccess: Send + Sync {
    fn authorize(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<Reservation, super::ProviderFailure>>;
    fn recheck(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<(), super::ProviderFailure>>;
    fn observe(
        &self,
        scope: InstallationDiscoveryScope,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), super::ProviderFailure>>;
}

pub trait GitInstallationProvider: Send + Sync {
    /// # Errors
    /// Rejects malformed state/challenge/callback without reflecting them.
    fn installation_authorization_url(
        &self,
        state: &ProtocolSecret,
        pkce_challenge: &str,
        callback_url: &str,
    ) -> Result<String, super::ProviderFailure>;

    /// Discover eligible choices through the exact current actor's App user consent.
    fn discover_installations<'a>(
        &'a self,
        _context: TenantContext,
        _scope: InstallationDiscoveryScope,
        _authorization: InstallationAuthorization,
        _access: &'a dyn GitInstallationDiscoveryAccess,
    ) -> BoxFuture<'a, ProviderResult<Vec<InstallationCandidate>>> {
        Box::pin(async {
            Err(super::ProviderFailure {
                kind: super::FailureKind::Unsupported,
                certainty: super::EffectCertainty::Rejected,
                metadata: Box::new(super::ProviderMetadata {
                    provider: super::ProviderKind::Git,
                    operation: super::Operation::GitInstallationAuthorization,
                    request_id: None,
                    delivery_id: None,
                    action_id: None,
                    requested_version: None,
                    observed_version: None,
                    rate: RateObservation::default(),
                }),
            })
        })
    }

    fn verify_installation<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        authorization: InstallationAuthorization,
    ) -> BoxFuture<'a, ProviderResult<InstallationSnapshot>>;

    fn inspect_repository<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<RepositoryInspection>>;
}

/// Lifecycle observations can invalidate authority; they cannot establish a
/// connection or restore readiness. No tenant identifier comes from a webhook.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstallationChange {
    Removed,
    Suspended,
    RequiresVerification,
    RepositorySelectionInvalid,
    RepositoriesRemoved(Vec<ExternalId>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallationEvent {
    pub app_id: ExternalId,
    pub delivery_id: ExternalId,
    pub installation_id: ExternalId,
    pub account_id: ExternalId,
    pub change: InstallationChange,
}

pub trait GitInstallationWebhook: Send + Sync {
    /// # Errors
    /// Authenticates every accepted delivery. `None` acknowledges a registered
    /// event that this package does not consume and schedules no workflow.
    fn verify_delivery(
        &self,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<Option<InstallationEvent>, super::ProviderFailure> {
        self.verify_installation_event(delivery_id, event, signature, body)
            .map(Some)
    }
    /// # Errors
    /// Rejects signature/content/event/identity failures without reflecting raw
    /// material. Signature verification precedes parsing.
    fn verify_installation_event(
        &self,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<InstallationEvent, super::ProviderFailure>;
}
