# Provider outbox and reconciliation

[ADR-0027](../adr/0027-transactional-provider-outbox.md) and forward migration
20 implement M4.5. Apply migration 20 before starting the new Manager. The
migration preserves the original UUIDv7 and issuing revision of schema-19
provider intents. Earlier task revisions and historical merges without a
recoverable exact PR and command binding are obsolete. Backfill also creates
one checkpoint for each exact scope with a current eligible completion.

## Issuing effects

The task reducer emits internal work and provider work through the same
transaction. The adapter writes the task projection, immutable event,
execution facts, transition intents, jobs, outbox and dispatch together.
Exact transition replay preserves the original event and effect. The effect's
composite foreign key ties its UUIDv7, version-one kind, project, task and
revision to the immutable issuer. The event preserves origin, actor, command
and correlation. The Plane target derives from the task's immutable work item
and scoped connection/workspace/project tuple. The merge effect also points
to the immutable PR observation of the bound lineage and command head.

| Issuer                  | Version-one delivery                                                                                                                           |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `plane_completed`       | Post an origin-marked completion comment with a stable body and effect marker, then independently read that exact marker on the same work item |
| Other `plane_*` intents | Retained in their typed deferred lanes for Plane status synchronization                                                                        |
| `merge_pull_request`    | Leased exact-head mutation and independent confirmation through the test-composed Git port in M4.7                                             |
| `verify_merge`          | Internal task job with the existing independent approval/head/check guard                                                                      |

The live Plane adapter currently reports comment operations unsupported.
Production records that disposition without fetching a credential or doing
provider I/O. Synthetic ticket providers qualify post and observation through
the same application/transaction boundary. Later adapters must use the
existing connection limiter, the narrow resource credential scope and
provider-native idempotency where available. A future fan-out gives each
provider mutation its own durable effect identity and normalized contract.

## Lock and crash boundaries

The unscoped dispatch queries expose bounded due routes with tenant ID,
effect or checkpoint ID, and due time. Migration 22 binds effect dispatch
to its immutable kind for lane selection. Work contexts are transaction-local
and exact. The issuer and delivery tables retain forced RLS. Scoped operators
use the separate platform administration repository.

1. Claim takes the exact effect row with `FOR UPDATE SKIP LOCKED` and publishes
   the corresponding route under a 30-second lease and a monotonic fence.
   The attempt ledger appends a claim fact.
2. Admission locks organization, project, task, current binding, and effect.
   The Plane comment issuer is the verified GitHub completion event on the
   current immutable task revision. A disabled project can finish this
   synchronization while that exact mapping remains available. Remapped or
   unavailable scopes fail closed. For a Git merge, the application rechecks
   exact-head human approval, checks, protections and the current command actor.
   Storage reauthorizes the actor and binds the current task and selected
   repository before committing the send marker.
3. Send admission commits the send marker immediately before I/O. A receipt
   can separately commit a known comment identity while the outcome stays
   unresolved. Result writes acquire effect then dispatch and compare owner,
   fence and expiry using PostgreSQL wall-clock time after lock waits. Attempt
   history and projection commit together. Any failed write rolls back.
4. A confirmed provider rejection permits bounded retry when classified as
   transient or throttled. Provider reset and retry hints can extend the local
   jittered schedule, including the earliest retry after a manual decision.
   Denial, invalid or missing scope, unsupported versions and exhaustion
   retain safe diagnostic codes. External result IDs and raw provider values
   stay outside unscoped routing and logs.
5. Death after acceptance and total loss of the response leave a durable
   marker. Recovery observes the original effect at the exact authorized
   resource. It also checks any known comment ID. The comment port offers no
   authoritative absence proof. Missing, partial or stale observations retain
   uncertainty, so takeover cannot resend a possibly accepted mutation.
   Matching independent observations converge on one committed delivery
   result with at-least-once delivery semantics.

Manager stops taking claims on shutdown and bounds in-flight handling to
five seconds. Unstarted, safe sends can be returned. An uncertain send
remains durable for recovery after expiry. Plane delivery attempts leave the
completed task state intact. The application exposes scoped delivery health
with safe status codes. Git confirmation commits its provider receipt,
authoritative completion, task event and the Plane comment intent together.
The production Git merge adapter and dispatch wiring belong to M8.6.
The fixture exercises both lanes through the walking skeleton.
[ADR-0034](../adr/0034-leased-merge-effect-admission.md) · [Walking skeleton](walking-skeleton.md)

## Audited recovery

The platform operator supplies scoped administrator authority, the exact
organization/project/effect, an expected fence and a bounded reason.
The adapter rechecks the active administrator under the user lock and
serializes the decision with delivery. An active lease or changed fence
conflicts. Retry accepts failed or uncertain work for the supported
contract. It preserves prior attempts and the original identity. A retry
with unresolved send evidence goes through observation first. Discard
accepts pending, uncertain, failed or deferred work and records a delivery
decision. It leaves any provider mutation, task status and retained work
as they were. The audit event captures the actual prior and committed
dispositions, fence, uncertainty, actor, reason and correlation in the
same transaction.

## Incremental reconciliation

The completion-comment feed pages retained, exhausted uncertain effects for
one organization, project, Plane connection, workspace and external project.
A checkpoint lease serializes owners and a foreign key binds the keyset
cursor to its exact resource/feed. The page transaction acquires checkpoint
and checkpoint routing before any exact effect rows, then acquires effect
and effect routing. It records one observation-only requeue for an eligible
effect and advances the cursor atomically. Effect rows already held by
another writer can be revisited on the next sweep.

Each claim runs at most 16 candidates. A full page advances the cursor and
permits another bounded claim. Empty or final pages reset the cursor and
schedule another sweep in five minutes. An expired cursor starts again at
the beginning. A failed page or stale checkpoint owner cannot commit any
requeues or cursor change. Replayed page decisions check current disposition
and preserve the one-time reconciliation fact. Duplicate or late provider
observations enter through the fenced outbox and never allocate another
mutation. Rate-limited observations stay in the normal delivery schedule.
Subsequent durable sweeps can pick up candidates inserted below a prior
cursor boundary. M6, M8 and M9 own their concrete provider and resource feeds.

Provider operations UI and operator HTTP entry points belong to M9.5.
Task APIs and SSE belong to M4.6. M4.2 maintains its separate Plane
eligibility and raw-delivery expiry processor.
