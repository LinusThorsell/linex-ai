# ADR-0027 Transactional provider outbox

- Status: Implementation decision within the approved v1 specification
- Work package: M4.5
- Spec references: §§4.4–4.5, 5.2–5.3, 6.3, 6.7, 9.3, 10.4, 11, 17, 20, 21.3, 22 and 25
- Extends: ADR-0001, ADR-0002, ADR-0016, ADR-0025 and ADR-0026

## Decision

Use the immutable transition intent as the version-one effect identity. The
composite issuer foreign key binds the effect to the tenant, project, task,
issuing revision and kind. The issuing event retains command and audit provenance.
Plane resource identity comes from the immutable task scope, which is checked
against current mappings before I/O. A Git merge records the immutable PR
observation supplying connection, repository, PR, lineage and head. The issuing
event binds the exact merge command. Neither binding grants provider authority.

Version one delivers a deterministic, origin-marked comment for verified
completion. Its body is derived only from the version and effect identity.
Other Plane operations and merge delivery remain durable in deferred lanes.
A later package allocating several mutations from one issuer must give each
mutation its own identity and normalized input contract. It must preserve the
identity and immutable meaning of an effect already issued.

Migration 20 carries schema-19 intents forward using their existing UUIDv7.
Historical effects superseded by a newer task revision are retained as obsolete.
A historical merge without recoverable exact head and PR evidence is obsolete.
Only an eligible current completion comment is scheduled for this consumer.
Existing migrations and bindings through 19 stay frozen.

Keep scoped delivery state and append-only attempts separate from unscoped due
routing. An exact work context can access the effect without accessing provider
credentials or task history. A separate ordinary Manager tenant transaction
locks organization, project, task, provider binding and effect in that order
for send admission. A claim or effect ID carries no send authority. Administrative
recovery uses the existing scoped platform administrator capability. It locks
the effect before dispatch, verifies the expected fence and current disposition,
and records its reason and outcome in the same transaction as the change.

Commit a send marker before I/O. Recovery of a marked send uses independent
observation without reissuing a mutation. The comment port has no authoritative
absence contract. Missing results and partial reads therefore leave the outcome
uncertain. Even a successful mutation receipt must be independently observed.
One authoritative delivery outcome can commit, with at-least-once delivery
semantics and no unconditional exactly-once guarantee from the provider.

The live Plane adapter has no comment capability in this package. Tests inject
a synthetic ticket port at the application boundary. The deployment gains no
permission, new credential audience, public route, worker operation, or database
routine or trigger. Operational dashboards and live GitHub and Plane status
work remain with their existing packages.

## Alternatives and consequences

A post-commit queue can lose the handoff after process death. Giving the
unscoped dispatcher the payload would expose provider bindings across tenants.
Keeping the dispatch projection separate adds a transactional write and keeps
cross-tenant access limited to routing facts. Preserving uncertainty can require
operator intervention when a provider has no complete observation.

Apply migration 20 before starting its Manager. Recovery uses a compatible
binary, forward correction or verified restore. The development contract and
implementation record carry specific verification evidence.
