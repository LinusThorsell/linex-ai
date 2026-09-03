use linex_domain::{
    Actor, CorrelationId, DomainEventId, OrganizationId, SystemActor, TenantEventEnvelope, UserId,
    UtcTimestamp,
};

#[test]
fn tenant_envelope_requires_and_preserves_explicit_domain_metadata() {
    let event_id = DomainEventId::generate();
    let organization_id = OrganizationId::generate();
    let occurred_at = "2026-09-03T12:34:56Z"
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

    assert_eq!(envelope.event_id(), event_id);
    assert_eq!(envelope.organization_id(), organization_id);
    assert_eq!(envelope.occurred_at(), occurred_at);
    assert_eq!(envelope.correlation_id(), correlation_id);
    assert_eq!(envelope.actor(), actor);
}

#[test]
fn human_and_system_actor_variants_are_explicit_and_distinct() {
    let user_id = UserId::generate();

    assert_eq!(Actor::User(user_id), Actor::User(user_id));
    assert_ne!(Actor::User(user_id), Actor::System(SystemActor::Manager));
}
