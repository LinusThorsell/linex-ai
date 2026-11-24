use std::sync::Arc;

use linex_domain::{
    Actor, CorrelationId, DomainEventId, OrganizationId, ProjectId, ProviderEffectId, SystemActor,
    UtcTimestamp,
};

use crate::{
    BoxFuture, TenancyFailure, TenantContext,
    ports::providers::{FailureKind, ObjectKey, ObjectStore, RateObservation, ResourceScope},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaneWorkKind {
    Eligibility,
    RawExpiry,
}

impl PlaneWorkKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eligibility => "eligibility",
            Self::RawExpiry => "raw_expiry",
        }
    }
}

/// Internal dispatch metadata only. It grants no authority to read a payload,
/// check out a provider credential or create tasks.
#[derive(Clone, Copy, Debug)]
pub struct PlaneWorkRoute {
    pub organization: OrganizationId,
    pub project: ProjectId,
    pub delivery: DomainEventId,
    pub kind: PlaneWorkKind,
}

impl PlaneWorkRoute {
    #[must_use]
    pub fn manager_context(self) -> TenantContext {
        TenantContext::new(
            self.organization,
            Actor::System(SystemActor::Manager),
            CorrelationId::generate(),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlaneWorkLease {
    pub route: PlaneWorkRoute,
    pub fence: i64,
}

#[derive(Clone, Debug)]
pub struct ExpiredPlaneObject {
    pub key: ObjectKey,
    pub scope: ResourceScope,
}

#[derive(Clone, Copy, Debug)]
pub enum PlaneRetry {
    AfterSeconds(u32),
    AfterProviderReset {
        reset: Option<UtcTimestamp>,
        seconds: u32,
    },
}

#[must_use]
pub fn queue_retry(fence: i64, kind: FailureKind, rate: &RateObservation) -> Option<PlaneRetry> {
    // The next check uses the shared limiter again and must still hold the
    // current mapping and lease.
    if kind == FailureKind::Throttled {
        return Some(PlaneRetry::AfterProviderReset {
            reset: rate.reset_at,
            seconds: rate
                .retry_after_seconds
                .unwrap_or(if rate.reset_at.is_some() { 1 } else { 60 })
                .max(1),
        });
    }
    if kind == FailureKind::Transient {
        let exponent = u32::try_from(fence).unwrap_or(8).min(8);
        return Some(PlaneRetry::AfterSeconds(1_u32 << exponent));
    }
    None
}

pub trait PlaneWorkRepository: Send + Sync {
    fn due_work(&self) -> BoxFuture<'_, Result<Vec<PlaneWorkRoute>, TenancyFailure>>;
    fn claim_work(
        &self,
        context: TenantContext,
        route: PlaneWorkRoute,
    ) -> BoxFuture<'_, Result<Option<PlaneWorkLease>, TenancyFailure>>;
    fn expired_object(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<ExpiredPlaneObject, TenancyFailure>>;
    fn finish_expiry(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
        retry: Option<PlaneRetry>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub trait PlaneEligibilityProcessor: Send + Sync {
    fn process(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub struct PlaneDeliveryProcessor {
    pub queue: Arc<dyn PlaneWorkRepository>,
    pub eligibility: Arc<dyn PlaneEligibilityProcessor>,
    pub objects: Arc<dyn ObjectStore>,
}

impl PlaneDeliveryProcessor {
    /// # Errors
    /// Returns safe database or transport categories. Already committed claims
    /// expire automatically if this invocation cannot publish a result.
    pub async fn poll_once(&self) -> Result<(), TenancyFailure> {
        let mut first_error = None;
        for route in self.queue.due_work().await? {
            if let Err(error) = self.process_route(route).await {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn process_route(&self, route: PlaneWorkRoute) -> Result<(), TenancyFailure> {
        let context = route.manager_context();
        let Some(lease) = self.queue.claim_work(context, route).await? else {
            return Ok(());
        };
        match route.kind {
            PlaneWorkKind::Eligibility => self.eligibility.process(context, lease).await,
            PlaneWorkKind::RawExpiry => {
                let object = self.queue.expired_object(context, lease).await?;
                let effect_id = ProviderEffectId::from_uuid(route.delivery.as_uuid())
                    .map_err(|_| TenancyFailure::Internal)?;
                let result = self
                    .objects
                    .delete(context, &object.scope, object.key, effect_id)
                    .await;
                // An expired object remains due until its exact-key deletion is confirmed.
                let retry = match result {
                    Ok(_) => None,
                    Err(error) if error.kind == FailureKind::Missing => None,
                    Err(error) => Some(
                        queue_retry(lease.fence, error.kind, &error.metadata.rate)
                            .unwrap_or(PlaneRetry::AfterSeconds(300)),
                    ),
                };
                self.queue.finish_expiry(context, lease, retry).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_preserves_provider_reset_and_bounds_transient_backoff() {
        let reset = UtcTimestamp::from_unix_timestamp_micros(123_000_000).unwrap();
        assert!(matches!(
            queue_retry(9, FailureKind::Throttled, &RateObservation {
                reset_at: Some(reset),
                ..RateObservation::default()
            }),
            Some(PlaneRetry::AfterProviderReset { reset: Some(value), seconds: 1 }) if value == reset
        ));
        let rate = RateObservation::default();
        assert!(matches!(
            queue_retry(99, FailureKind::Transient, &rate),
            Some(PlaneRetry::AfterSeconds(256))
        ));
        assert!(queue_retry(1, FailureKind::Denied, &rate).is_none());
    }
}
