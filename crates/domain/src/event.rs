//! Minimal tenant-scoped domain-event foundations.

use core::fmt::Debug;

use crate::{Actor, CorrelationId, DomainEventId, OrganizationId, UtcTimestamp};

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// A payload defined and controlled by the domain layer.
///
/// The trait is sealed so provider, transport, and persistence payload types cannot
/// become domain events by implementing it in another crate.
///
/// ```compile_fail
/// use linex_domain::DomainEventPayload;
///
/// #[derive(Debug)]
/// struct ProviderPayload;
/// impl DomainEventPayload for ProviderPayload {}
/// ```
pub trait DomainEventPayload: sealed::Sealed + Debug + Send + Sync + 'static {}

/// Metadata shared by every tenant-scoped domain event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TenantEventEnvelope {
    event_id: DomainEventId,
    organization_id: OrganizationId,
    occurred_at: UtcTimestamp,
    correlation_id: CorrelationId,
    actor: Actor,
}

impl TenantEventEnvelope {
    #[must_use]
    pub const fn new(
        event_id: DomainEventId,
        organization_id: OrganizationId,
        occurred_at: UtcTimestamp,
        correlation_id: CorrelationId,
        actor: Actor,
    ) -> Self {
        Self {
            event_id,
            organization_id,
            occurred_at,
            correlation_id,
            actor,
        }
    }

    #[must_use]
    pub const fn event_id(self) -> DomainEventId {
        self.event_id
    }

    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.organization_id
    }

    #[must_use]
    pub const fn occurred_at(self) -> UtcTimestamp {
        self.occurred_at
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn actor(self) -> Actor {
        self.actor
    }
}

/// A typed tenant-scoped domain event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainEvent<P: DomainEventPayload> {
    envelope: TenantEventEnvelope,
    payload: P,
}

impl<P: DomainEventPayload> DomainEvent<P> {
    #[must_use]
    pub const fn new(envelope: TenantEventEnvelope, payload: P) -> Self {
        Self { envelope, payload }
    }

    #[must_use]
    pub const fn envelope(&self) -> &TenantEventEnvelope {
        &self.envelope
    }

    #[must_use]
    pub const fn payload(&self) -> &P {
        &self.payload
    }

    #[must_use]
    pub fn into_parts(self) -> (TenantEventEnvelope, P) {
        (self.envelope, self.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::{DomainEvent, DomainEventPayload, TenantEventEnvelope, sealed};
    use crate::{Actor, CorrelationId, DomainEventId, OrganizationId, SystemActor, UtcTimestamp};

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct TestPayload {
        revision: u64,
    }

    impl sealed::Sealed for TestPayload {}
    impl DomainEventPayload for TestPayload {}

    #[test]
    fn event_preserves_injected_identity_scope_time_correlation_actor_and_payload() {
        let event_id = DomainEventId::generate();
        let organization_id = OrganizationId::generate();
        let occurred_at = "2026-09-03T12:34:56.123456Z"
            .parse::<UtcTimestamp>()
            .expect("fixture timestamp is valid");
        let correlation_id = CorrelationId::generate();
        let actor = Actor::System(SystemActor::Manager);
        let envelope = TenantEventEnvelope::new(
            event_id,
            organization_id,
            occurred_at,
            correlation_id,
            actor,
        );
        let event = DomainEvent::new(envelope, TestPayload { revision: 7 });

        assert_eq!(event.envelope().event_id(), event_id);
        assert_eq!(event.envelope().organization_id(), organization_id);
        assert_eq!(event.envelope().occurred_at(), occurred_at);
        assert_eq!(event.envelope().correlation_id(), correlation_id);
        assert_eq!(event.envelope().actor(), actor);
        assert_eq!(event.payload().revision, 7);
    }
}
