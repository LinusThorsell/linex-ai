# ADR-0028 Task API and durable replay

- Status: Implementation decision within the approved v1 specification
- Work package: M4.6
- Extends: ADR-0004, ADR-0010, ADR-0014–0016, ADR-0025–0027
- Spec references: §§4.4–4.5, 5.3, 6.7, 17–20, 21.3, 24–25

## Decision

Task reads use explicit organization paths. An organization list uses the
operational projection for all roles and can filter to an authorized project.
Task detail and timeline offer separate operational and Developer-or-higher
projections. Ordinary task lookup and pages require current membership and
project access. Cross-tenant reads use separate reason-bearing administrator
routes and commit audit for the exact requested scope before returning data.
Protected queries select named fields and omit snapshots and raw provider
payloads. The Plane author identity is available through Developer detail.
Author filtering applies only to projects with current source-view authority.
Archived lifecycle, scheduling and synchronization facts stay independent.

Migration 21 adds nullable Plane list metadata and scoped keyset indexes.
The authoritative observation is the independently retrieved, resource-bound
Plane work item. Retained rows without observations keep unknown values.
Search is bounded literal matching over work-item identifier and title.
Priority is ordered urgent, high, medium, then low, none and unknown.
Within each priority band use task creation time and task UUID ascending.
Commit the initial metadata with the eligible task. Reobservations require
a newer provider timestamp to replace the metadata. Equal, missing, or older
timestamps cannot establish a newer observation. No provider I/O participates
in a list query. Migrations 1–20 and their executable bindings are frozen.

Encode versioned keyset and replay positions with HMAC-SHA-256 using a
domain-separated signing key derived from the mounted key for credential
envelopes. Replicas share that key and may verify against keys retained in
the existing keyring configuration. Tokens contain scope and position only.
List filters are bound by a digest of their normalized values. Each page
reauthorizes through the current application and PostgreSQL boundaries.
Pagination is a live keyset query. State and priority changes can move rows
across its boundary. Clients refresh after changes when they need a new view.

Per-task replay uses the immutable sequence of task revisions. The task lock
serializes appends and projection advancement. Each revision and its event
commit together. Stream snapshots register a revision in a consistent scoped
read. Subsequent bounded revision reads can observe commits on any replica.
Missing or invalid positions cause resync. Existing M4.5 sync health may
change at the same task revision. Stream it as committed replacement state,
with its current value always included upon connection. Historical events use
their own revision and are independent of that latest-value projection.

Recheck the original session and current capability/generation before each
protected delivery. After a changed authorization generation or loss of the
session, end the stream. Bound work while idle with polling and while blocked
with connection limits, and stop streams when the Manager begins shutdown.
The stream does not own queued provider effects or authorize recipients for
a later notification product. Use the committed organization, project, task
and event IDs as that product's deduplication and reauthorization inputs.

Command routes submit normalized browser intent to the existing application
commands. Exact replays use the immutable M4.3 command identity. The existing
transition receipt and committed job/effect dispositions support the operation
resource. Any browser-supplied merge head is an expected head, checked against
the durable GitHub observation. Verified inputs continue to enter via
existing trusted application paths.

Use the M4.2 independent Plane read as the source of the browser eligibility
projection. Persist only the eligibility category and the exact settings
and project revision where it was read. It admits a command only during
the bounded validity interval and while those pins remain current.
Connection removal clears the associated eligibility proof under the same
organization lock used by browser command acceptance.
Preparation still requires its own live proof before scheduling or provider
effects. An absent or stale observation fails closed. Retry cannot treat a
known or potentially retained branch as intact without the trusted Git proof.

## Alternatives and consequences

A global sequence assigned before commit can advance past an uncommitted
writer. Per-task revisions already serialize commits for the streams that
M4.6 serves. An in-memory event bus would require separate recovery and
cannot establish authority on another replica. Using snapshots to populate
ordinary lists would expose source to the Viewer query path and leave
work without an execution unrepresented.

M4.7 uses these boundaries for the walking skeleton. M9.2 owns the task UI
and its reconnect/organization-switch behavior. M9.4 owns notification
storage, retention, inbox behavior, audit browsing and exports. M9.5 owns
administrative provider operations. Existing worker and provider boundaries
continue to apply.

## Verification

Qualify the migration and exact runtime catalog, explicit projections,
tenant and role isolation, keyset scope and ordering, operation atomicity,
and independent-pool replay and authority changes. Apply migration 21
before deploying the schema-21 Manager. Use a compatible binary, forward
correction or verified restore for rollback.
