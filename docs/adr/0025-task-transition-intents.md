# ADR-0025 Task transition intents

- Status: Implementation decision within the approved v1 specification
- Spec references: §§4.4, 5.2, 6.7, 8.2–8.3, 9.3, 10.4, 11, 17
- Work package: M4.3

## Context

Schema 17 has an immutable task timeline and execution facts. It has no
durable relation for work caused by task transitions. The Plane ingestion
queue is specific to work-item reads and raw delivery expiry.

## Decision

Forward migration 18 adds a version-one intent ledger scoped to the
organization, project, task, and issuing event revision. Each kind appears
at most once per revision. The record keeps the settings revision number
for attempt preparation, a reserved branch lineage identity, and the
superseded lineage for restart. The exact settings revision remains
referenced by the existing project-scoped unique key. The intent can
reference an execution without delegating assignment authority. A separate
append-only PR observation binds the selected repository, PR number, head
and lineage to its task event. A restart preserves earlier observations.
Scoped platform commands record their existing administrative basis and
audit reason.

The row records intent only. It grants no authority to call a provider,
schedule a worker, or merge a pull request. Consumers must reload current
task state and authority under the existing locks. M4.4 and M4.5 own
claims, delivery, reconciliation and recovery. M8 owns the external Git
operations and names. The ledger has forced RLS and insert/read access
within the existing workflow authority. Viewer projections do not gain
access. No new helper, procedure, trigger, provider permission, or
credential audience is introduced.

The transition transaction writes immutable command identity, current
projection, event, safe audit, execution facts and intents together as
applicable. Provider reads take place outside the transaction. Exact
command replay returns the original event identity and cannot issue
another intent.

## Alternatives and consequences

Reusing the Plane-specific queue would mix unrelated leases and retention
with task progression. Encoding executable intent in timeline reason
strings would lose typed references and a database uniqueness boundary.
The new relation preserves both with no runner dependency.

Migrations 1–17 and their executable bindings remain frozen. Migration 18
is applied before deploying a schema-18 Manager. Recovery uses a
compatible binary or a verified restore.

## Verification

Qualify clean and schema-17 upgrades, catalog and privilege checks,
runtime-role races, cross-tenant denial, stale fencing and late rollback.
