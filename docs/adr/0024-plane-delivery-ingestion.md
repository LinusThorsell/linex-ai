# ADR-0024: Durable Plane delivery admission and eligibility

- Status: Implementation decision within the approved v1 specification
- Spec references: §§5.2–5.3, 6.3–6.7, 8.2–8.3, 9.1–9.3, 16–18, 24–25
- Work package: M4.2
- Extends: ADR-0017, ADR-0021, ADR-0022 and ADR-0023

## Admission

Reuse the authenticated project callback, its shared ingress budget and its
encrypted signing secret. The provider adapter verifies exact bytes before
parsing and supplies normalized identifiers and event types. An explicit
foreign project is rejected. A signed minimal delete or comment lacking
project identity can be retained under the callback's project as an unconfirmed
observation. It cannot verify setup, create a task or authorize a command.
Later consumers must independently confirm scope and actor before any effect.

A project reference and normalized input use the existing immutable
connection delivery identity. The signed v2 event ID is a correlation fact.
Plane can assign a new delivery ID to a retry, and neither identifier is an
ordering or version signal.

Reserve a durable, opaque object key before writing raw bytes. A project-scoped
reservation pins the body digest and current secret, mapping and project
generation. Only a verified delivery can reserve or finalize it. A successful
object write and a fenced finalization commit are both required before HTTP
200. After interruption, an exact retry can finish the same reservation.
Changing the bytes under an existing delivery identity fails closed. Raw objects
are private, expire after seven days based on PostgreSQL time and have a durable,
retryable deletion path, including for abandoned reservations. Raw content
and object keys are excluded from user, task, audit and ordinary error
projections. The callback router suppresses access logs and traces for the
locator-bearing path.

## Processing

Use an ingestion-specific durable processing projection with a database-time
lease and monotonic fencing. Jobs operate in explicit tenant context. Any
unscoped dispatch index contains only internal routing identifiers and due
times, with access reserved to the Manager dispatch context. The claim does
not authorize provider or task effects.

Create and update events request an independent read of the work item through
the existing connection limiter. Eligibility consumes the current provider
state and independently verified trigger label ID. Webhook payload fields,
identifiers and timestamps do not establish current work-item state. Other
supported events are retained for their owning lifecycle or command package.
An optional Plane automation account UUID lives in the immutable settings
revision. Eligibility compares it with the independently read assignee IDs.

Finalization serializes with organization and project lifecycle, settings,
mapping and credential changes. Under that boundary it rechecks the claim,
current authority and readiness, and commits the queued task with its exact
settings pin, initial event, safe audit and the delivery disposition.
Lifetime connection/work-item uniqueness remains authoritative, including
after cancellation and failure. No transaction spans provider or object I/O.

Manager runtime connections disable PostgreSQL JIT. Cold policy-expanded
queries spend less time compiling, with the same forced RLS predicates and
transactions.

## Consequences and verification

Database acceptance is separate from subsequent task processing. Plane can
receive HTTP 200 while the project has unmet scheduling prerequisites. The
readiness report clears only the ingestion prerequisite once the durable path
is configured. Worker startup and later credential validators retain their
existing gates.

The forward migration starts at 17. Migrations 1–16 and their executable
bindings remain frozen. No provider permission, credential audience,
database owner bypass or RLS-helper exception is introduced.

Adapter, policy and real HTTP/database tests cover normalization, response
loss, replay conflicts, stale generations, restart, competing replicas,
retention and tenant isolation. The implementation record owns gate results.

[Plane webhook delivery and payload reference](https://developers.plane.so/dev-tools/intro-webhooks)
