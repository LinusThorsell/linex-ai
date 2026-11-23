//! Incremental reconciliation of unresolved effects through the outbox.

use linex_domain::{
    Actor, CorrelationId, DomainEventId, OrganizationId, SystemActor, UtcTimestamp,
};

use crate::{BoxFuture, TenantContext};

use super::WorkflowFailure;

pub const RECONCILIATION_INTERVAL_SECONDS: i64 = 300;
pub const CURSOR_LIFETIME_SECONDS: i64 = 900;
pub const PAGE_SIZE: i64 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointRoute {
    pub organization: OrganizationId,
    pub id: DomainEventId,
}

impl CheckpointRoute {
    #[must_use]
    pub fn manager_context(self) -> TenantContext {
        TenantContext::new(
            self.organization,
            Actor::System(SystemActor::Manager),
            CorrelationId::generate(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointLease {
    pub route: CheckpointRoute,
    pub owner: DomainEventId,
    pub fence: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconciliationCursor {
    pub after: DomainEventId,
    pub expires_at: UtcTimestamp,
}

impl ReconciliationCursor {
    #[must_use]
    pub fn current(self, observed: UtcTimestamp) -> Option<Self> {
        (self.expires_at > observed).then_some(self)
    }
}

pub trait ReconciliationRepository: Send + Sync {
    fn due_checkpoints(&self) -> BoxFuture<'_, Result<Vec<CheckpointRoute>, WorkflowFailure>>;
    fn claim_checkpoint(
        &self,
        route: CheckpointRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<CheckpointLease>, WorkflowFailure>>;
    fn reconcile_page(
        &self,
        lease: CheckpointLease,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_restarts_the_scope_bound_keyset_at_its_beginning() {
        let expires_at = UtcTimestamp::from_unix_timestamp_micros(10).unwrap();
        let cursor = ReconciliationCursor {
            after: DomainEventId::generate(),
            expires_at,
        };
        assert_eq!(
            cursor.current(UtcTimestamp::from_unix_timestamp_micros(9).unwrap()),
            Some(cursor)
        );
        assert_eq!(cursor.current(expires_at), None);
    }
}
