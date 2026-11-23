//! Narrow durable setup workflow; general jobs/outboxes remain with Milestone 4.
use super::{
    SetupBinding,
    plane::{LabelAdmission, PlaneSetupResult},
};
use crate::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, IdempotencyInput,
    PlatformAdminContext, PlatformScope, ProtocolSecret, TenancyFailure, TenantContext,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential,
        limiter::{RatePolicy, Reservation},
    },
    ports::providers::{
        EffectReceipt, ProviderFailure, ProviderResult, RateObservation, TicketLabelName,
        TicketRequestAccess, TicketSetupProvider,
    },
};
use linex_domain::{
    AdministrativeReason, ConnectionOperationId, CorrelationId, OrganizationId, ProjectId,
    ProviderEffectId, Revision, UserId, UtcTimestamp,
};
use std::sync::Arc;

/// Authorities contain sealed project grants or separate audited administration.
#[derive(Clone, Debug)]
pub enum SetupAuthority {
    Project(AuthorizationGrant<ConfigureProjectSettings>),
    Administrator {
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    },
}
impl SetupAuthority {
    /// # Errors
    /// Global administration and mismatched tenant scope cannot configure setup.
    pub fn organization_id(&self) -> Result<OrganizationId, TenancyFailure> {
        match self {
            Self::Project(grant) => Ok(grant.scope().organization_id()),
            Self::Administrator { context, .. } => match context.scope() {
                PlatformScope::Organization(id) => Ok(id),
                PlatformScope::Global => Err(TenancyFailure::Forbidden),
            },
        }
    }
    /// # Errors
    /// A project capability is required, never organization authority alone.
    pub fn project_id(&self) -> Result<ProjectId, TenancyFailure> {
        match self {
            Self::Project(grant) => grant.scope().project_id().ok_or(TenancyFailure::Forbidden),
            Self::Administrator { project, .. } => Ok(*project),
        }
    }
    #[must_use]
    pub fn actor(&self) -> UserId {
        match self {
            Self::Project(grant) => grant.actor_user_id(),
            Self::Administrator { context, .. } => context.administrator_id(),
        }
    }
    #[must_use]
    pub fn correlation_id(&self) -> CorrelationId {
        match self {
            Self::Project(grant) => grant.correlation_id(),
            Self::Administrator { context, .. } => context.correlation_id(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupOperationState {
    Pending,
    Running,
    Succeeded,
    Failed,
    Canceled,
}
impl SetupOperationState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupFailureCode {
    PermissionMissing,
    ResourceMissing,
    RateLimited,
    Unavailable,
    InvalidResponse,
    StaleConfiguration,
    Forbidden,
}
impl SetupFailureCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PermissionMissing => "permission_missing",
            Self::ResourceMissing => "resource_missing",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::InvalidResponse => "invalid_response",
            Self::StaleConfiguration => "stale_configuration",
            Self::Forbidden => "forbidden",
        }
    }
}
#[derive(Clone, Debug)]
pub struct SetupOperation {
    pub id: ConnectionOperationId,
    pub number: Revision,
    pub state: SetupOperationState,
    pub created_at: UtcTimestamp,
    pub finished_at: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
    pub error: Option<SetupFailureCode>,
}
#[derive(Clone, Debug)]
pub struct SetupLease {
    pub operation_id: ConnectionOperationId,
    pub fence: i64,
    pub provider_generation: i64,
    pub attempt: u16,
    pub binding: SetupBinding,
    pub trigger_label: String,
    pub in_progress_state: Option<String>,
    pub done_state: Option<String>,
    pub target_branch: Option<String>,
    pub workflow_edits: bool,
}
pub struct SetupCredentialCheckout {
    pub binding: CredentialBinding,
    pub encrypted: EncryptedCredential,
    pub reservation: Reservation,
}
pub struct StartProjectSetup {
    pub expected: Revision,
    pub idempotency: IdempotencyInput,
    pub initial_locator: super::webhook::CallbackLocator,
}
#[derive(Clone, Debug)]
pub struct SetupOverview {
    pub ingestion_available: bool,
    pub webhook: super::webhook::ProjectWebhookConfiguration,
    pub latest_operation: Option<SetupOperation>,
    pub observed_at: Option<UtcTimestamp>,
    pub observation_current: bool,
    pub plane: Option<PlaneSetupResult>,
    pub github: Option<super::git::GitSetupResult>,
    pub github_error: Option<SetupFailureCode>,
}

/// Separate interfaces retain the ordinary/platform access boundary at routes.
pub trait ProjectSetupRepository: Send + Sync {
    fn overview(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<SetupOverview, TenancyFailure>>;
    fn start(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: StartProjectSetup,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>>;
    fn operation(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>>;
}
pub trait PlatformProjectSetupRepository: Send + Sync {
    fn overview_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<SetupOverview, TenancyFailure>>;
    fn start_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: StartProjectSetup,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>>;
    fn operation_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>>;
}

/// Internal execution methods carry explicit scope on every call. Implementations
/// recheck current authority, versions and DB-time leases under short transactions.
/// They never retain a transaction while awaiting a provider.
pub trait SetupExecutionRepository: Send + Sync {
    fn git_admit(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<crate::connections::limiter::Admission, TenancyFailure>>;
    fn git_observe(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn claim(
        &self,
        authority: SetupAuthority,
        operation: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<SetupLease>, TenancyFailure>>;
    fn recheck(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn checkout(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<SetupCredentialCheckout, ProviderFailure>>;
    fn observe_rate(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>>;
    fn prepare_label(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        name: TicketLabelName,
    ) -> BoxFuture<'_, Result<LabelAdmission, ProviderFailure>>;
    fn record_catalog(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        labels: Vec<crate::ports::providers::TicketLabel>,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>>;
    fn record_label(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        effect: ProviderEffectId,
        result: ProviderResult<EffectReceipt>,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>>;
    fn complete_plane(
        &self,
        authority: SetupAuthority,
        lease: SetupLease,
        result: Result<PlaneSetupResult, ProviderFailure>,
        github: Option<Result<super::git::GitSetupResult, ProviderFailure>>,
        retry_delay: Option<u32>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}
pub trait TicketSetupFactory: Send + Sync {
    /// # Errors
    /// Factory errors are safe categories without credential or payload content.
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketSetupProvider>, ProviderFailure>;
}
pub struct ProjectSetupService {
    pub repository: Arc<dyn SetupExecutionRepository>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub factory: Arc<dyn TicketSetupFactory>,
    pub github_factory: Option<Arc<dyn crate::ports::providers::GitSetupFactory>>,
    pub github_rate_policy: RatePolicy,
    pub plane_rate_policy: RatePolicy,
    pub random: Arc<dyn crate::SecureRandom>,
}
impl ProjectSetupService {
    /// # Errors
    /// Executes one bounded, persisted attempt; a later authorized poll resumes
    /// pending/expired work. Provider errors are persisted, never raw UI errors.
    pub async fn run(
        self: Arc<Self>,
        authority: SetupAuthority,
        operation: ConnectionOperationId,
    ) -> Result<(), TenancyFailure> {
        let Some(lease) = self.repository.claim(authority.clone(), operation).await? else {
            return Ok(());
        };
        let session = Arc::new(Session {
            service: self.clone(),
            authority: authority.clone(),
            lease: lease.clone(),
        });
        let context = TenantContext::new(
            authority.organization_id()?,
            linex_domain::Actor::User(authority.actor()),
            authority.correlation_id(),
        );
        let result = match self.factory.create(session.clone()) {
            Ok(provider) => {
                super::plane::reconcile(
                    provider.as_ref(),
                    session.as_ref(),
                    context,
                    &lease.binding.plane_scope,
                    &lease.trigger_label,
                    lease.in_progress_state.as_deref(),
                    lease.done_state.as_deref(),
                )
                .await
            }
            Err(error) => Err(error),
        };
        let github = if result.is_ok() {
            self.inspect_github(session.clone(), context, &lease).await
        } else {
            None
        };
        let retry = result
            .as_ref()
            .err()
            .map(|error| {
                crate::connections::service::retry_delay(
                    error.kind,
                    &error.metadata.rate,
                    lease.attempt,
                    self.random.as_ref(),
                )
            })
            .transpose()?
            .flatten();
        self.repository
            .complete_plane(authority, lease, result, github, retry)
            .await
    }
    async fn inspect_github(
        &self,
        session: Arc<Session>,
        context: TenantContext,
        lease: &SetupLease,
    ) -> Option<Result<super::git::GitSetupResult, ProviderFailure>> {
        use crate::ports::providers::{ExternalId, FailureKind, RefName, Resource};
        let factory = self.github_factory.as_ref()?;
        Some(
            async {
                let provider = factory.create_setup(session)?;
                let repository = Resource {
                    scope: lease.binding.github_scope.clone(),
                    id: ExternalId::new(lease.binding.github_repository_id.to_string())
                        .map_err(|_| git_failure(FailureKind::InvalidInput))?,
                };
                let reference = lease
                    .target_branch
                    .as_ref()
                    .map(|name| RefName::new(name.clone()))
                    .transpose()
                    .map_err(|_| git_failure(FailureKind::InvalidInput))?;
                let observation = provider
                    .inspect_setup(context, &repository, reference.as_ref())
                    .await?;
                super::git::validate(
                    &repository,
                    reference.as_ref(),
                    lease.workflow_edits,
                    observation.value,
                )
                .map_err(|_| git_failure(FailureKind::InvalidData))
            }
            .await,
        )
    }
}

fn git_failure(kind: crate::ports::providers::FailureKind) -> ProviderFailure {
    let mut error = denied();
    error.kind = kind;
    error.metadata.provider = crate::ports::providers::ProviderKind::Git;
    error.metadata.operation = crate::ports::providers::Operation::GitSetupRead;
    error
}

struct Session {
    service: Arc<ProjectSetupService>,
    authority: SetupAuthority,
    lease: SetupLease,
}
impl Session {
    fn git_scope_matches(
        &self,
        context: TenantContext,
        scope: &crate::ports::providers::ResourceScope,
        target: &crate::ports::providers::InstallationRequestTarget,
    ) -> Result<(), ProviderFailure> {
        use crate::ports::providers::InstallationRequestTarget;
        if context.organization_id() != self.lease.binding.organization_id
            || scope != &self.lease.binding.github_scope
            || !matches!(target,InstallationRequestTarget::InspectSetupRepository(id) if id.as_str()==self.lease.binding.github_repository_id.to_string())
        {
            return Err(git_failure(crate::ports::providers::FailureKind::Denied));
        }
        Ok(())
    }
}
impl crate::ports::providers::GitInstallationAccess for Session {
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a crate::ports::providers::ResourceScope,
        target: &'a crate::ports::providers::InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<Reservation, ProviderFailure>> {
        Box::pin(async move {
            use crate::{connections::limiter::Admission, ports::providers::FailureKind};
            self.git_scope_matches(context, scope, target)?;
            match self
                .service
                .repository
                .git_admit(
                    self.authority.clone(),
                    self.lease.clone(),
                    self.service.github_rate_policy,
                )
                .await
                .map_err(|_| git_failure(FailureKind::Denied))?
            {
                Admission::Reserved(reservation) => Ok(reservation),
                Admission::WaitUntil(reset) => {
                    let mut error = git_failure(FailureKind::Throttled);
                    error.metadata.rate.remaining = Some(0);
                    error.metadata.rate.reset_at = Some(reset);
                    Err(error)
                }
            }
        })
    }
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a crate::ports::providers::ResourceScope,
        target: &'a crate::ports::providers::InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.git_scope_matches(context, scope, target)?;
            self.service
                .repository
                .recheck(self.authority.clone(), self.lease.clone())
                .await
                .map_err(|_| git_failure(crate::ports::providers::FailureKind::Denied))
        })
    }
    fn observe(
        &self,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.service
                .repository
                .git_observe(
                    self.authority.clone(),
                    self.lease.clone(),
                    reservation,
                    rate,
                    throttled,
                )
                .await
                .map_err(|_| git_failure(crate::ports::providers::FailureKind::Denied))
        })
    }
}
impl Session {
    fn scope_matches(
        &self,
        context: TenantContext,
        scope: &crate::ports::providers::ResourceScope,
    ) -> Result<(), ProviderFailure> {
        if context.organization_id() != self.lease.binding.organization_id
            || scope != &self.lease.binding.plane_scope
        {
            return Err(denied());
        }
        Ok(())
    }
}
impl TicketRequestAccess for Session {
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a crate::ports::providers::ResourceScope,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.scope_matches(context, scope)?;
            self.service
                .repository
                .recheck(self.authority.clone(), self.lease.clone())
                .await
                .map_err(|_| denied())
        })
    }
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a crate::ports::providers::ResourceScope,
        priority: crate::connections::limiter::RequestPriority,
    ) -> BoxFuture<'a, Result<crate::ports::providers::TicketRequestPermit, ProviderFailure>> {
        Box::pin(async move {
            self.scope_matches(context, scope)?;
            if priority != crate::connections::limiter::RequestPriority::Routine {
                return Err(denied());
            }
            let checkout = self
                .service
                .repository
                .checkout(
                    self.authority.clone(),
                    self.lease.clone(),
                    self.service.plane_rate_policy,
                )
                .await?;
            let credential = self
                .service
                .encryption
                .decrypt(checkout.binding, &checkout.encrypted)
                .map_err(|_| denied())?;
            Ok(crate::ports::providers::TicketRequestPermit {
                credential,
                reservation: checkout.reservation,
                continuation_binding: format!(
                    "linex-setup-v1:{}:{}:{}",
                    self.lease.operation_id,
                    self.lease.fence,
                    self.lease.binding.plane_credential_version
                )
                .into_bytes(),
            })
        })
    }
    fn observe(
        &self,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        self.service.repository.observe_rate(
            self.authority.clone(),
            self.lease.clone(),
            reservation,
            rate,
            throttled,
        )
    }
}
impl super::plane::PlaneSetupJournal for Session {
    fn record_catalog<'a>(
        &'a self,
        labels: &'a [crate::ports::providers::TicketLabel],
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        self.service.repository.record_catalog(
            self.authority.clone(),
            self.lease.clone(),
            labels.to_vec(),
        )
    }
    fn prepare<'a>(
        &'a self,
        name: &'a TicketLabelName,
    ) -> BoxFuture<'a, Result<LabelAdmission, ProviderFailure>> {
        self.service.repository.prepare_label(
            self.authority.clone(),
            self.lease.clone(),
            name.clone(),
        )
    }
    fn record<'a>(
        &'a self,
        effect: ProviderEffectId,
        result: &'a ProviderResult<EffectReceipt>,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        self.service.repository.record_label(
            self.authority.clone(),
            self.lease.clone(),
            effect,
            result.clone(),
        )
    }
}
fn denied() -> ProviderFailure {
    use crate::ports::providers::{
        EffectCertainty, FailureKind, Operation, ProviderKind, ProviderMetadata,
    };
    ProviderFailure {
        kind: FailureKind::Denied,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation: Operation::TicketLabels,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate: RateObservation::default(),
        }),
    }
}

/// The binding uses the project UUID as the logical encrypted record namespace;
/// credential type prevents substitution with any organization API key envelope.
#[must_use]
/// # Panics
/// Only if the typed project `UUIDv7` invariant has been violated internally.
pub fn webhook_secret_binding(
    organization: OrganizationId,
    project: ProjectId,
    version: linex_domain::CredentialVersionId,
) -> CredentialBinding {
    CredentialBinding {
        organization_id: organization,
        connection_id: linex_domain::ProviderConnectionId::from_uuid(project.as_uuid())
            .expect("project IDs are UUIDv7"),
        version_id: version,
        credential_type: crate::connections::CredentialType::TicketWebhookSecret,
    }
}
/// # Errors
/// A one-time webhook secret must be a bounded, nonempty opaque UTF-8 value.
pub fn validate_webhook_secret(value: ProtocolSecret) -> Result<ProtocolSecret, TenancyFailure> {
    let text = value
        .expose_text()
        .map_err(|_| TenancyFailure::InvalidInput)?;
    if text.is_empty()
        || text.len() > 4096
        || text.chars().any(char::is_control)
        || text.trim() != text
    {
        return Err(TenancyFailure::InvalidInput);
    }
    Ok(value)
}
