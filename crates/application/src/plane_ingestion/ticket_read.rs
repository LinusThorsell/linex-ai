use std::sync::Arc;

use linex_domain::{
    ConnectionOperationId, CredentialVersionId, Revision, SettingsRevisionId, UtcTimestamp,
};

use crate::{
    BoxFuture, TenancyFailure, TenantContext,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential,
        limiter::{RatePolicy, RequestPriority, Reservation},
    },
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, Operation, ProviderFailure, ProviderKind,
        ProviderMetadata, RateObservation, Resource, ResourceScope, TicketProvider,
        TicketRequestAccess, TicketRequestPermit, WorkItem,
    },
};

use super::{PlaneEligibilityProcessor, PlaneRetry, PlaneWorkLease, queue_retry};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaneReadTarget {
    pub resource: Resource,
    pub workspace: String,
    pub plane_project_id: ExternalId,
    pub plane_discovery_id: ConnectionOperationId,
    pub settings_id: SettingsRevisionId,
    pub settings_number: Revision,
    pub credential_version: CredentialVersionId,
    pub trigger_label: ExternalId,
    pub automation_identity: Option<ExternalId>,
    /// The qualified setup observation. Without it the target is for lifecycle monitoring.
    pub setup: Option<PlaneSetupQualification>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaneSetupQualification {
    pub operation_number: Revision,
    pub observed_at: UtcTimestamp,
}

pub enum PlaneCredentialAdmission {
    WaitUntil(UtcTimestamp),
    Granted {
        binding: CredentialBinding,
        encrypted: EncryptedCredential,
        reservation: Reservation,
    },
}

pub enum PlaneAssessment {
    Stale,
    Missing,
    Read(Box<WorkItem>),
    Retry(PlaneRetry),
    ProviderFailed,
}

pub trait PlaneEligibilityRepository: Send + Sync {
    fn read_target(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<Option<PlaneReadTarget>, TenancyFailure>>;
    fn recheck_target<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>>;
    fn checkout<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
        policy: RatePolicy,
        priority: RequestPriority,
    ) -> BoxFuture<'a, Result<PlaneCredentialAdmission, TenancyFailure>>;
    fn record_rate<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>>;
    fn finish_eligibility(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: Option<PlaneReadTarget>,
        result: PlaneAssessment,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub trait TicketReadFactory: Send + Sync {
    /// # Errors
    /// Returns a safe adapter initialization failure.
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketProvider>, ProviderFailure>;
}

pub struct PlaneEligibilityService {
    pub repository: Arc<dyn PlaneEligibilityRepository>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub factory: Arc<dyn TicketReadFactory>,
    pub rate_policy: RatePolicy,
}

impl PlaneEligibilityProcessor for PlaneEligibilityService {
    fn process(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let target = self.repository.read_target(context, lease).await?;
            let assessment = if let Some(target) = target.as_ref() {
                let provider = self.factory.create(Arc::new(ReadAccess {
                    repo: self.repository.clone(),
                    encryption: self.encryption.clone(),
                    policy: self.rate_policy,
                    context,
                    lease,
                    target: target.clone(),
                }));
                let result = match provider {
                    Ok(provider) => provider.read_work_item(context, &target.resource).await,
                    Err(error) => Err(error),
                };
                match result {
                    Ok(item) if item.value.resource == target.resource => {
                        PlaneAssessment::Read(Box::new(item.value))
                    }
                    Ok(_) => PlaneAssessment::ProviderFailed,
                    Err(error) if error.kind == FailureKind::Missing => PlaneAssessment::Missing,
                    Err(error) => queue_retry(lease.fence, error.kind, &error.metadata.rate)
                        .map_or(PlaneAssessment::ProviderFailed, PlaneAssessment::Retry),
                }
            } else {
                PlaneAssessment::Stale
            };
            self.repository
                .finish_eligibility(context, lease, target, assessment)
                .await
        })
    }
}

struct ReadAccess {
    repo: Arc<dyn PlaneEligibilityRepository>,
    encryption: Arc<dyn CredentialEncryption>,
    policy: RatePolicy,
    context: TenantContext,
    lease: PlaneWorkLease,
    target: PlaneReadTarget,
}

pub(crate) fn read_failure(kind: FailureKind, rate: RateObservation) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation: Operation::TicketRead,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate,
        }),
    }
}

fn unavailable(error: TenancyFailure) -> ProviderFailure {
    read_failure(
        if error == TenancyFailure::Forbidden {
            FailureKind::Denied
        } else {
            FailureKind::Transient
        },
        RateObservation::default(),
    )
}

impl ReadAccess {
    fn verify_scope(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
    ) -> Result<(), ProviderFailure> {
        if context != self.context || *scope != self.target.resource.scope {
            return Err(unavailable(TenancyFailure::Forbidden));
        }
        Ok(())
    }
}

impl TicketRequestAccess for ReadAccess {
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.verify_scope(context, scope)?;
            self.repo
                .recheck_target(context, self.lease, &self.target)
                .await
                .map_err(unavailable)
        })
    }

    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        priority: RequestPriority,
    ) -> BoxFuture<'a, Result<TicketRequestPermit, ProviderFailure>> {
        Box::pin(async move {
            self.verify_scope(context, scope)?;
            match self
                .repo
                .checkout(context, self.lease, &self.target, self.policy, priority)
                .await
                .map_err(unavailable)?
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
                        .map_err(|_| unavailable(TenancyFailure::Unavailable))?;
                    Ok(TicketRequestPermit {
                        credential,
                        reservation,
                        continuation_binding: self
                            .lease
                            .route
                            .delivery
                            .as_uuid()
                            .as_bytes()
                            .to_vec(),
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
            self.repo
                .record_rate(
                    self.context,
                    self.lease,
                    &self.target,
                    reservation,
                    rate,
                    throttled,
                )
                .await
                .map_err(unavailable)
        })
    }
}
