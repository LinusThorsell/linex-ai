# ADR-0032 Task GitHub binding invalidation

- Status: Implementation decision within the approved v1 specification
- Work package: M4.6
- Extends: ADR-0012, ADR-0024, ADR-0028 and ADR-0031

## Decision

Keep one internal GitHub binding record per configured project with a setup
operation. It records the exact selected repository, GitHub connection
revision, repository observation and setup number. Setup admission records
that binding in the same transaction as its operation and audit. The
existing independent checks still determine setup and ticket eligibility.

The GitHub catalog writers invalidate mismatched project bindings in the
same transaction as their established provider updates. Affected scopes
are the connection for installation changes and the exact repository for a
repository change. GitHub events cannot restore an invalidated binding. A
new setup admission against the current provider catalog can establish a
new binding. Browser availability and command acceptance require a current
binding for commands that require project readiness. Cancel retains its
existing policy.

The projection is internal to the task and configuration paths. Its forced
RLS permits task actors to read their project binding and allows authorized
provider writers to mark only mismatching bindings invalid. Original provider
rows, credential grants and external API permissions use their existing
scopes. The mutation paths retain the organization lock, which serializes
catalog invalidation with command acceptance and setup admission.

## Compatibility and verification

Extend the in-progress migration 21 with a scoped projection and backfill
from the latest retained setup operation and its selected repository. A
missing binding leaves readiness unverified. Migrations 1–20 remain frozen.

Verify that an authenticated GitHub removal sent to one replica invalidates
a fresh ticket proof on a second replica. Check that unrelated repository
removals, replays and Cancel retain their established behavior. Verify the
populated upgrade, scoped writes and exact runtime catalog.
