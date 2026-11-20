# ADR-0022: Relational workflow persistence foundation

- Status: Implementation decision within the approved v1 specification
- Date: 2026-11-04
- Spec references: §§4–6, 8.3, 11, 16–18, 25, 28
- Work package: M4.1
- Implements: ADR-0001, ADR-0002, ADR-0016 and ADR-0020

## Decision

Implement the persistence classes in ADR-0001 directly. Every child carries
organization/project/task identity and constrained parent references. Definitions,
snapshots, facts, assignment epochs, terminal results and corrections have
insert/read privileges only. Only task and execution-runtime projections have
column-scoped updates. No runtime delete, business trigger, routine or new RLS
helper is introduced. Deferred foreign keys require definitions/current events,
runtime rows and terminal results to commit as complete aggregates.

Task lifecycle and scheduling remain distinct. Storage appends preserve task
lifecycle; M4.3 owns lifecycle transitions and independently verified completion
guards. M4.1 supplies narrow transactions for recording immutable intent/facts,
not an execution service or a public creation endpoint. A stored observation or
successful terminal storage write is never independent verification authority.

Initial definitions bind the task's exact settings; ordinary continuations retain
the previous attempt's pin; restart binds the current head. A derived retention
column on immutable settings permits a composite foreign key to the creation-time
retention captured in a definition. No later result consults today's settings.
The settings head contains only relational revision metadata. A scoped SELECT
policy permits current Developers and trusted Manager contexts to resolve that
metadata; source-containing revisions retain their existing configuration RLS.
No configuration endpoint or source permission is added to the Developer role.

Developer storage transactions must serialize with project remapping. A project
UPDATE policy allows that role to lock its current project with `WITH CHECK
(false)`, using existing column privileges. It authorizes no project mutation.
Viewer reads use column-minimal SELECTs without task/project write locks.

Reconstruction checks contiguous revisions, timestamp order, assignment/fence
identity, typed fact references and terminal agreement, and compares the result
with the stored runtime projection. Inconsistent history fails closed; M4.1
implements no automatic repair. Corrections have a target-bound ordered
predecessor chain and append factual annotations without changing authoritative
transition history. Later corrections to state require M4.3's normal decisions.

Credential, worker/server/generation and artifact references remain explicitly
unavailable through CHECK constraints until their owning packages add real
scoped foreign keys and availability checks. Assignment reservations contain no
worker identity or capability and cannot authorize execution data. M4.4/M6 own
operational assignment; M5 owns credentials; M7 owns complete input/result
builders and artifacts. No placeholder provider validator is created.

## Boundaries and verification

Delivery identity stores safe normalized metadata and digests only; M3.6 setup
receipts stay separate. M4.2 owns verified ingestion, raw retention, eligibility
and successful acknowledgement. M4.3–M4.7 retain their planned boundaries.

Command fingerprints use SHA-256 over versioned, length-tagged canonical bytes
constructed by Rust application policy. They bind organization, project, task,
actor, origin/kind, source identity/version, provider actor, delivery, expected
revision, instruction, merge head and the caller's normalized source digest.
Fresh internal record IDs do not change replay identity. Unknown provider versions
remain null and use their immutable delivery identity instead of invented ordering.

Migration 15 is forward-only. Migrations 1–14 and executable bindings remain
unchanged. Rollback requires a compatible binary, forward fix or verified restore.
Runtime-role tests must prove isolation, role revocation, exact ACL/RLS catalogs,
immutable update/delete denial, two-pool races, rollback, deterministic replay,
real task remap guards and unforced plans at 10,000 retained tasks. The acceptance
map and implementation record own actual verification results.
