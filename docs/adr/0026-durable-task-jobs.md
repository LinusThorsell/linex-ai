# ADR-0026 Durable task jobs

- Status: Implementation decision within the approved v1 specification
- Work package: M4.4
- Spec references: §§5.3, 6.3, 6.7, 11, 17, 21.3, 25
- Extends: ADR-0001, ADR-0002, ADR-0016, ADR-0025

## Decision

Use one job per internal transition intent. Its UUIDv7 is the issuing intent's
identity. The intent remains immutable. Version 1 uses typed relational
references for the payload. Tenant, project, task, revision, kind and execution
must match the issuer. A transition inserts its intents and the corresponding
jobs and dispatch rows in its existing transaction. Forward migration 19
materializes the schema-18 internal intents by the same identity. An exact
transition replay has no second enqueue path. Versions without a decoder
cannot reach a handler.

Give the Manager dispatcher only an index of due job identities, tenant IDs,
kinds, priority and due times. Dispatch can neither read a job's scoped payload
nor modify it. Job operations install a transaction-local Manager context for
the exact tenant and identity. This narrow context remains available for
retained obligations after ordinary tenant or project access ends. It carries
no access to the task, execution, provider, user or project tables. Normal
workflow and administrative operations retain their existing authorization.

Keep claims, renewal and retry operations on job and dispatch rows. Transition
results first take the existing actor, organization, project and task/runtime
locks as applicable. Stage the observation and lock the job for finalization.
Every writer acquires the job before changing its dispatch row. Take no
aggregate lock from a claim, renewal, release or failure transaction. The
guarded final write checks wall-clock PostgreSQL time after all possible lock
waits. Any task update, execution facts, audit and new intents roll back if the
job loses its lease before that write. Provider I/O is outside these
transactions. Neither attempt count nor fence grants an execution capability.

The schema-19 Manager can complete exact cleanup obligations for the current
worker-free schema. M4.1 assignments are reservations and cannot carry a
worker, server or boot generation. In an accessible project, an independently
verified cleanup may complete the current cancellation through the normal
task reducer. After ordinary access ends, only the retained obligation can
finish. A later worker package must replace that proof with independent
verification of the exact retained resource. Preparation uses the existing
checked workflow path and a typed independent ticket/snapshot result. Known
jobs for later verifiers may remain pending until their consumer is installed.
The queue grants no provider permission. Plane effects and merge delivery
remain in the transition ledger for the outbox consumer.

Lease expiry and release permit redelivery under the same identity and a
higher fence. Attempts are delivery attempts. They do not allocate execution
attempts. Unclassified external outcomes must be independently reconciled before
an effect can be attempted again. Shutdown closes claim intake and bounds the
current drain. A claim may be returned early only when no uncertain effect
needs reconciliation.

## Alternatives and consequences

Reusing the Plane ingestion queue would mix independent retention and workflow
authorities. Giving its dispatcher access to full job rows would also expose
task and execution references across tenants. A separate dispatch relation
costs one bounded atomic write per job change and needs no view bypass or
database routine. A post-commit enqueue introduces a second commit and
requires independent replay or repair. Atomic insertion avoids that boundary.

Deploy migration 19 before starting the new Manager. Migrations 1–18 and
their runnable bindings remain immutable. Recovery uses a compatible binary,
forward correction or verified restore. No RLS helper exception, database
routine, worker capability, credential audience or HTTP API is introduced.

Runtime-role tests cover dispatch isolation, exact scope and identity,
independent replica claims, clock fencing, crash recovery and atomic rollback.
The implementation record carries the verification results.
