# ADR-0002: Separate worker-generation identity from execution capabilities

- Status: Accepted
- Date: 2026-09-03
- Deciders: Linus Thorsell
- Spec references: Sections 5.1–5.3, 13.1, 14.2–14.6, 17–18, 24
- Work packages: M5.3, M6.2, M6.4–M6.6, M7.4–M7.5

## Context

The specification requires a ready worker to connect, self-check, and await assignment. It also describes the enrolled bearer identity as execution-scoped. A ready-but-unassigned worker has no execution to which that identity can be scoped.

Giving an unassigned worker a tenant-capable credential would create unnecessary cross-tenant exposure. Re-enrolling the whole boot generation for every assignment would conflate machine authenticity with task authorization and complicate same-server lifecycle management.

The protocol needs two independently revocable layers: proof that a trusted Supervisor belongs to the expected server/boot generation, and authority for that Supervisor to handle one current execution.

## Decision drivers

- An unassigned worker must have no tenant, source, artifact, or credential access.
- Every execution operation must be bound to organization, task, execution, generation, and current fence.
- The Supervisor must reconnect to any Manager replica without sticky state.
- Cancellation, loss, rebuild, and reassignment must immediately reject stale operations.
- Credentials must remain root-only and absent from agent processes.
- The design should use normal opaque capabilities and database state rather than a complex PKI in v1.

## Considered options

### Option A — Make enrollment identity execution-scoped

Do not enroll until an execution is selected, or re-enroll for every assignment. This leaves no clean identity for ready-state health and lifecycle control and tightly couples provisioning to scheduling.

### Option B — Use one generation identity for every operation

Authenticate the generation and consult its current database assignment for all calls. This is simpler, but a stolen generation identity has a broader and less obvious authorization surface, and execution/audience scoping is not carried by a distinct revocable credential.

### Option C — Generation transport identity plus execution capability

Use enrollment to create a narrowly privileged generation identity. Atomically create a separate short-lived capability when assigning an execution. Require both the current generation and current execution fence for data-plane operations.

## Decision

Select Option C.

### Generation identity

- Enrollment consumes the specification's random, hashed, 15-minute, single-use token after validating expected Hetzner server, source expectation, boot generation, and protocol.
- Successful enrollment issues a random opaque bearer identity bound in PostgreSQL to worker ID, server ID, boot generation, protocol version, expiry, and optional persisted organization affinity. Store only a verifier hash where recovery is unnecessary.
- It is valid for at most 30 minutes and is renewed/rotated after at most 15 minutes while the same generation remains valid.
- It may authenticate an outbound connection, heartbeat, self-check, renewal, command acknowledgement, and safe lifecycle diagnostics. It may receive a minimal assignment envelope.
- By itself it cannot retrieve issue/repository inputs, receive Codex or tenant secrets, call Git/OCI brokers, upload task logs/evidence/results, or invoke any tenant/execution data endpoint.
- It is revoked whenever the generation is fenced, lost, rebuilt, quarantined, or deleted.

### Execution capability

- In the same database transaction that creates the active assignment epoch and advances its monotonic fence, Manager creates a random opaque execution capability.
- It is bound to the organization, project, task, execution, worker, server, boot generation, assignment epoch/fencing token, protocol version, allowed operation audiences, and expiry. The stored record contains a verifier hash rather than a recoverable bearer value.
- It lasts no more than 15 minutes and may rotate only while the execution, assignment epoch, generation, project, and organization are all still active and authorized.
- The assignment envelope delivered over the generation-authenticated channel contains only the capability and minimum routing metadata. Source content and secrets are fetched only through execution-authorized operations after Manager rechecks the assignment.
- Each worker data-plane endpoint validates the generation identity, execution capability, operation audience, current database assignment, fence, expiry, and tenant ownership. Matching an execution ID alone is never sufficient.
- Completion, cancellation, worker loss, assignment replacement, project/org suspension, or generation fencing revokes renewal and causes all old capabilities, results, and uploads to be rejected. Manager revokes first; local Supervisor deletion is defense in depth.
- Supervisor stores both credentials root-only with mode `0600`, sends them only in TLS authorization headers, and never exposes them through child environments, arguments, logs, repository files, or broad IPC.

### Ready state and affinity

- A never-occupied clean generation may be `ready` with no organization affinity and can be selected globally. Its generation identity still has no tenant authority.
- The first assignment transaction atomically binds the server and current generation metadata to that organization before issuing the execution capability. That affinity grants no tenant-data operation to the generation identity by itself.
- Once a server has been occupied, the server record becomes permanently organization-affined for its remaining lifetime. A clean rebuild creates a new generation identity but retains that server-level affinity.
- A rebuilt ready worker may be assigned only to the same organization. Cross-organization work requires deletion and a newly created server.
- Assignment uses a serializable/locked scheduling transaction that verifies readiness, compatibility, affinity, limits, and the absence of another active assignment before issuing the execution capability.

No capability is a platform or provider credential. Manager remains the only holder of Hetzner, Plane, GitHub App, S3, encryption, and other control-plane credentials.

## Consequences

### Positive

- Ready workers can be authenticated without possessing tenant authority.
- A leaked execution capability has narrow tenant, operation, generation, fence, and time bounds.
- Rebuild and execution cancellation have distinct, deterministic revocation boundaries.
- Any Manager replica can validate authorization from PostgreSQL without connection affinity.

### Negative and residual risk

- Two credential lifecycles and endpoint authorization checks increase protocol complexity.
- A compromised root Supervisor can use the active execution capability until Manager revokes or it expires; the Supervisor is already part of the trusted computing base.
- Hetzner/control-plane compromise can still falsify infrastructure state and remains an upstream risk.

### Follow-up

- M6.4 defines the protocol messages, storage, hash/rotation algorithm, expiry behavior, and endpoint audience matrix.
- M6.2/M6.6 implement the locked affinity and assignment transition.
- M5.3/M7.4 ensure tenant credentials are sent only after execution capability validation.
- M7.5 requires exact execution capability for scoped uploads.
- Threat and integration tests must cover idle, assignment, rotation, cancellation, reconnect, rebuild, and stale upload races.

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| WORK-03: enrollment and generation authenticity | Enrollment/renewal endpoints and token store | Replay, wrong server/source/generation, expiry, rotation, and protocol mismatch tests |
| WORK-05: no cross-org reuse | Scheduler transaction and server affinity | Never-occupied global assignment, same-org rebuild, and cross-org rejection tests |
| CRED-03: credential only after assignment | Credential delivery endpoint | Generation-only request denied; stale/current execution capability matrix |
| API-02: scoped replay-safe worker API | Every `/worker/v1` data endpoint | Audience, expiry, fence, generation, tenant, and duplicate request tests |
| T18: stale identity/result attack | Manager/worker adversarial suite | Old generation and old execution capability cannot reconnect, upload, or finalize |

## Compatibility and rollback

This decision precedes the public worker protocol. The protocol version must distinguish generation authentication from execution authorization from its first supported version. Future claim/audience additions must be backward-compatible or require an explicit protocol-version rollout. Revocation and database schema migrations are forward-only; rollback is permitted only to a binary that understands both credential classes and the active schema.

## Approval

This is a technical interpretation that preserves the specified worker lifecycle while reducing unassigned-worker authority. The product owner approved it on 2026-09-03.
