//! Scoped Plane verification for browser commands with an expired ticket proof.

use std::sync::Arc;

use linex_domain::{AdministrativeReason, Revision, workflow::TaskLifecycle};

use crate::{
    AuthorizationGrant, BoxFuture, TenantContext,
    connections::{
        CredentialEncryption,
        limiter::{RatePolicy, RequestPriority, Reservation},
    },
    plane_ingestion::{PlaneCredentialAdmission, PlaneReadTarget, TicketReadFactory, read_failure},
    ports::providers::{
        FailureKind, ProviderFailure, RateObservation, ResourceScope, TicketRequestAccess,
        TicketRequestPermit, WorkItem,
    },
};

use super::{
    CommandRecord, WorkflowFailure,
    queries::TaskBrowserSession,
    transitions::{CommandReceipt, TaskCommandCapability},
};

pub struct BrowserPlaneCommand<C: TaskCommandCapability> {
    pub grant: AuthorizationGrant<C>,
    pub command: CommandRecord,
    pub expected_state: TaskLifecycle,
    pub session: TaskBrowserSession,
    pub administrative_reason: Option<AdministrativeReason>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct BrowserPlaneTarget {
    pub read: PlaneReadTarget,
    pub project_revision: Revision,
    pub connection_revision: Revision,
    pub authorization_generation: i64,
}

pub trait BrowserPlaneRefreshRepository: Send + Sync {
    fn refresh_target<'a, C: TaskCommandCapability>(
        &'a self,
        command: &'a BrowserPlaneCommand<C>,
    ) -> BoxFuture<'a, Result<Option<BrowserPlaneTarget>, WorkflowFailure>>;

    fn recheck_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        command: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
    ) -> BoxFuture<'a, Result<(), WorkflowFailure>>;

    fn checkout_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        command: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
        policy: RatePolicy,
    ) -> BoxFuture<'a, Result<PlaneCredentialAdmission, WorkflowFailure>>;

    fn observe_refresh_rate<'a, C: TaskCommandCapability>(
        &'a self,
        command: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'a, Result<(), WorkflowFailure>>;

    fn finish_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        command: &'a BrowserPlaneCommand<C>,
        observation: Option<(&'a BrowserPlaneTarget, &'a WorkItem)>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>>;
}

pub struct BrowserPlaneRefreshService {
    pub encryption: Arc<dyn CredentialEncryption>,
    pub factory: Arc<dyn TicketReadFactory>,
    pub rate_policy: RatePolicy,
}

impl BrowserPlaneRefreshService {
    /// # Errors
    /// Returns the current command denial or failure after reauthorization.
    pub async fn refresh_and_submit<C: TaskCommandCapability>(
        &self,
        repository: Arc<impl BrowserPlaneRefreshRepository + 'static>,
        command: BrowserPlaneCommand<C>,
    ) -> Result<CommandReceipt, WorkflowFailure> {
        let command = Arc::new(command);
        let Some(target) = repository.refresh_target(&command).await? else {
            return repository.finish_refresh(&command, None).await;
        };
        let access = Arc::new(BrowserReadAccess {
            repository: repository.clone(),
            command: command.clone(),
            target: target.clone(),
            encryption: self.encryption.clone(),
            policy: self.rate_policy,
        });
        let provider = self.factory.create(access);
        let result = match provider {
            Ok(provider) => {
                provider
                    .read_work_item(command.grant.tenant_context(), &target.read.resource)
                    .await
            }
            Err(error) => Err(error),
        };
        let limit = result.as_ref().err().and_then(|error| {
            (error.kind == FailureKind::Throttled).then_some(WorkflowFailure::PlaneRateLimited {
                reset_at: error.metadata.rate.reset_at,
                retry_after_seconds: error.metadata.rate.retry_after_seconds,
            })
        });
        let item = result.ok().map(|observation| observation.value);
        let verified = item
            .as_ref()
            .filter(|item| item.resource == target.read.resource)
            .map(|item| (&target, item));
        let result = repository.finish_refresh(&command, verified).await;
        if result == Err(WorkflowFailure::PrerequisiteUnavailable)
            && let Some(limit) = limit
            && repository.refresh_target(&command).await?.as_ref() == Some(&target)
        {
            return Err(limit);
        }
        result
    }
}

struct BrowserReadAccess<C: TaskCommandCapability, R> {
    repository: Arc<R>,
    command: Arc<BrowserPlaneCommand<C>>,
    target: BrowserPlaneTarget,
    encryption: Arc<dyn CredentialEncryption>,
    policy: RatePolicy,
}

fn denied() -> ProviderFailure {
    read_failure(FailureKind::Denied, RateObservation::default())
}

impl<C: TaskCommandCapability, R> BrowserReadAccess<C, R> {
    fn require_scope(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
    ) -> Result<(), ProviderFailure> {
        if context != self.command.grant.tenant_context()
            || *scope != self.target.read.resource.scope
        {
            return Err(denied());
        }
        Ok(())
    }
}

impl<C: TaskCommandCapability, R: BrowserPlaneRefreshRepository> TicketRequestAccess
    for BrowserReadAccess<C, R>
{
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.require_scope(context, scope)?;
            self.repository
                .recheck_refresh(&self.command, &self.target)
                .await
                .map_err(|_| denied())
        })
    }

    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        priority: RequestPriority,
    ) -> BoxFuture<'a, Result<TicketRequestPermit, ProviderFailure>> {
        Box::pin(async move {
            self.require_scope(context, scope)?;
            if priority != RequestPriority::Routine {
                return Err(denied());
            }
            match self
                .repository
                .checkout_refresh(&self.command, &self.target, self.policy)
                .await
                .map_err(|_| denied())?
            {
                PlaneCredentialAdmission::WaitUntil(reset) => Err(read_failure(
                    FailureKind::Throttled,
                    RateObservation {
                        remaining: Some(0),
                        reset_at: Some(reset),
                        retry_after_seconds: None,
                    },
                )),
                PlaneCredentialAdmission::Granted {
                    binding,
                    encrypted,
                    reservation,
                } => {
                    let credential = self
                        .encryption
                        .decrypt(binding, &encrypted)
                        .map_err(|_| denied())?;
                    let mut continuation_binding = Vec::with_capacity(32);
                    continuation_binding
                        .extend_from_slice(self.command.command.task_id.as_uuid().as_bytes());
                    continuation_binding.extend_from_slice(
                        self.target.read.credential_version.as_uuid().as_bytes(),
                    );
                    Ok(TicketRequestPermit {
                        credential,
                        reservation,
                        continuation_binding,
                    })
                }
            }
        })
    }

    fn observe(
        &self,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.repository
                .observe_refresh_rate(&self.command, &self.target, reservation, rate, throttled)
                .await
                .map_err(|_| denied())
        })
    }
}
