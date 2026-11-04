//! Bounded durable connection execution, current authority and retry policy.
use super::{
    ConnectionAuthority, ConnectionHealth, ConnectionLease, ConnectionOperationKind,
    ConnectionRepository, CredentialEncryption, DiscoveredProject,
    limiter::{Admission, ConnectionRequestGate, RatePolicy, RequestPriority, Reservation},
};
use crate::{
    BoxFuture, SecureRandom, TenancyFailure, TenantContext,
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, Operation, PageLimit, PageRequest,
        ProviderFailure, ProviderKind, ProviderMetadata, RateObservation, ResourceScope,
        TicketDiscoveryProvider, TicketRequestAccess, TicketRequestPermit,
    },
};
use linex_domain::Actor;
use linex_domain::{ConnectionOperationId, ProviderConnectionId};
use std::{collections::BTreeSet, sync::Arc};

pub trait TicketDiscoveryFactory: Send + Sync {
    /// # Errors
    /// Returns safe provider failure when the adapter cannot be constructed.
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketDiscoveryProvider>, ProviderFailure>;
}
pub struct ConnectionService {
    pub repository: Arc<dyn ConnectionRepository>,
    pub gate: Arc<dyn ConnectionRequestGate>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub factory: Arc<dyn TicketDiscoveryFactory>,
    pub policy: RatePolicy,
    pub random: Arc<dyn SecureRandom>,
}
impl ConnectionService {
    /// One finite lease attempt. A later authorized poll resumes expired/pending work.
    /// # Errors
    /// No credential, provider body or dynamic diagnostic enters this result.
    pub async fn run(
        self: Arc<Self>,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        operation: ConnectionOperationId,
    ) -> Result<(), TenancyFailure> {
        let Some(lease) = self
            .repository
            .claim(authority.clone(), connection, operation)
            .await?
        else {
            return Ok(());
        };
        let access = Arc::new(Session {
            service: self.clone(),
            authority: authority.clone(),
            lease: lease.clone(),
        });
        let context = TenantContext::new(
            authority.organization_id()?,
            Actor::User(authority.actor()),
            authority.correlation_id(),
        );
        let scope = ResourceScope {
            organization_id: authority.organization_id()?,
            connection_id: connection,
            namespace: ExternalId::new(lease.operation.workspace_slug.clone())
                .map_err(|_| TenancyFailure::InvalidInput)?,
        };
        let result = match self.factory.create(access) {
            Ok(provider) => discover(provider, context, scope, lease.operation.kind).await,
            Err(error) => Err(error),
        };
        let (health, projects, complete, retry) = match result {
            Ok((projects, complete)) => (ConnectionHealth::Healthy, projects, complete, None),
            Err(error) => {
                let health = ConnectionHealth::from_failure(error.kind);
                let retry = retry_delay(
                    error.kind,
                    &error.metadata.rate,
                    lease.attempt,
                    self.random.as_ref(),
                )?;
                (health, Vec::new(), false, retry)
            }
        };
        self.repository
            .complete(authority, lease, health, projects, complete, retry)
            .await
    }
}

/// Backoff policy, bounded attempts, and independent jitter are application rules.
/// # Errors
/// Secure random failure fails closed without retrying credential use.
pub fn retry_delay(
    kind: FailureKind,
    rate: &RateObservation,
    attempt: u16,
    random: &dyn SecureRandom,
) -> Result<Option<u32>, TenancyFailure> {
    if attempt >= 4 || !matches!(kind, FailureKind::Transient | FailureKind::Throttled) {
        return Ok(None);
    }
    let bytes = random.bytes(2).map_err(|_| TenancyFailure::Internal)?;
    let jitter = u32::from(bytes.expose()[0]) % 4;
    let minimum = if kind == FailureKind::Throttled {
        60
    } else {
        1_u32 << attempt.min(5)
    };
    Ok(Some(
        minimum
            .max(rate.retry_after_seconds.unwrap_or(0))
            .saturating_add(jitter),
    ))
}

async fn discover(
    provider: Arc<dyn TicketDiscoveryProvider>,
    context: TenantContext,
    scope: ResourceScope,
    kind: ConnectionOperationKind,
) -> Result<(Vec<DiscoveredProject>, bool), ProviderFailure> {
    let mut page = PageRequest {
        limit: PageLimit::new(100).expect("bounded page"),
        continuation: None,
    };
    let mut projects = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..20 {
        let result = provider.list_projects(context, &scope, page).await?;
        if kind == ConnectionOperationKind::Test {
            return Ok((Vec::new(), false));
        }
        for p in result.value.items {
            if !seen.insert(p.id.clone()) {
                return Err(failure(
                    FailureKind::InvalidData,
                    RateObservation::default(),
                ));
            }
            projects.push(p);
        }
        if projects.len() > 2000 {
            return Err(failure(
                FailureKind::InvalidData,
                RateObservation::default(),
            ));
        }
        match result.value.next {
            None => return Ok((projects, true)),
            Some(next) => {
                page = PageRequest {
                    limit: PageLimit::new(100).expect("bounded page"),
                    continuation: Some(next),
                }
            }
        }
    }
    Err(failure(
        FailureKind::InvalidData,
        RateObservation::default(),
    ))
}

struct Session {
    service: Arc<ConnectionService>,
    authority: ConnectionAuthority,
    lease: ConnectionLease,
}
impl TicketRequestAccess for Session {
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            if context.organization_id() != self.lease.binding.organization_id
                || scope.organization_id != context.organization_id()
                || scope.connection_id != self.lease.binding.connection_id
                || scope.namespace.as_str() != self.lease.operation.workspace_slug
            {
                return Err(failure(FailureKind::Denied, RateObservation::default()));
            }
            self.service
                .repository
                .credential(self.authority.clone(), self.lease.clone())
                .await
                .map_err(map_failure)?;
            Ok(())
        })
    }
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        priority: RequestPriority,
    ) -> BoxFuture<'a, Result<TicketRequestPermit, ProviderFailure>> {
        Box::pin(async move {
            if context.organization_id() != self.lease.binding.organization_id
                || scope.organization_id != context.organization_id()
                || scope.connection_id != self.lease.binding.connection_id
                || scope.namespace.as_str() != self.lease.operation.workspace_slug
                || priority != RequestPriority::Routine
            {
                return Err(failure(FailureKind::Denied, RateObservation::default()));
            }
            let reservation = self
                .service
                .gate
                .reserve(
                    self.authority.clone(),
                    self.lease.clone(),
                    self.service.policy,
                    priority,
                )
                .await
                .map_err(map_failure)?;
            let reservation = match reservation {
                Admission::Reserved(r) => r,
                Admission::WaitUntil(reset) => {
                    return Err(failure(
                        FailureKind::Throttled,
                        RateObservation {
                            remaining: Some(0),
                            reset_at: Some(reset),
                            retry_after_seconds: None,
                        },
                    ));
                }
            };
            let encrypted = self
                .service
                .repository
                .credential(self.authority.clone(), self.lease.clone())
                .await
                .map_err(map_failure)?;
            let credential = self
                .service
                .encryption
                .decrypt(self.lease.binding, &encrypted)
                .map_err(|_| failure(FailureKind::Permanent, RateObservation::default()))?;
            let continuation_binding = format!(
                "linex-ticket-discovery-v1:{}:{}:{}",
                self.lease.operation.id,
                self.lease.binding.version_id,
                self.lease.connection_revision.get()
            )
            .into_bytes();
            Ok(TicketRequestPermit {
                credential,
                reservation,
                continuation_binding,
            })
        })
    }
    fn observe(
        &self,
        r: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.service
                .gate
                .observe(
                    self.authority.clone(),
                    self.lease.clone(),
                    r,
                    rate,
                    throttled,
                )
                .await
                .map_err(map_failure)
        })
    }
}
fn map_failure(error: TenancyFailure) -> ProviderFailure {
    failure(
        match error {
            TenancyFailure::Unavailable => FailureKind::Transient,
            _ => FailureKind::Denied,
        },
        RateObservation::default(),
    )
}
fn failure(kind: FailureKind, rate: RateObservation) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation: Operation::TicketProjects,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate,
        }),
    }
}
