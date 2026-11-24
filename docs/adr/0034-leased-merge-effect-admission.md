# ADR-0034 Leased merge effect admission

- Status: Implementation decision within the approved v1 specification
- Work package: M4.7
- Extends: ADR-0025, ADR-0026, ADR-0027
- Spec references: §§4.4, 5.2–5.3, 10.4, 11.1, 17, 25.2–25.5

Schema 21 records a deferred merge intent with the exact command, PR and
head. Its dispatch projection serves the completion-comment lane. The
delivery success constraint requires a comment identity for every kind.
M4.7 needs a claimable merge effect and a verified merge disposition to
test recovery through the existing outbox.

The leased verification job admits the existing effect identity into a
merge dispatch lane in the same transaction as the `merging` transition.
Keep the routing projection limited to the existing due metadata plus the
effect kind. Historical deferred effects retain their disposition. An
independently verified merge result binds the original repository, PR and
head. Its provider identity uses the action field. The Plane comment keeps
its existing comment identity. The effect scopes and provider roles remain
those of the current workflow.

Before sending, recheck the immutable command actor, organization and
project authority, configured repository, current task revision, PR head,
human approval, checks and protections. Commit the send marker within the
effect lease. The provider merge request carries the expected head. A
possibly accepted send requires independent observation. Successful
confirmation commits the effect outcome, `completed` task, event and
Plane completion intent together under the current lease. Late writers
lose the same job, execution and effect fences used by the existing flows.

The Manager's existing completion-comment dispatcher continues to consume
that lane. The merge consumer uses an explicit provider port supplied only
by the integration fixture during M4.7. Preserve current product routes,
provider permissions and credential audiences. Live GitHub merge and
direct human merge reconciliation remain M8.6. Live Plane labels and state
synchronization remain M8.7.

An in-memory effect handoff would lose the original send decision on
restart. Reusing the comment identity would give a different provider
result the wrong durable meaning. Forward migration 22 can preserve
migrations 1–21 and keep the two outcomes explicit. Its verification must
cover populated schema-21 upgrade, exact runtime grants and forced RLS,
unforced dispatch plans, crash recovery and rejection of stale scope,
authorization, approvals and leases.
