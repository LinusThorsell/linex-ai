# ADR-0014: Project roles and authorization kernel

- Status: Accepted
- Date: 2026-09-07
- Deciders: Product owner and implementation owner
- Spec references: Sections 3, 4.3–4.5, 5.3, 6.3, 6.7, 18, 20, 24–25
- Work packages: M2.4, with extension points for M2.5, M3.4, M4.6, M5, and M8

## Context

M2.4 must make every later application operation consume a current,
non-forgeable authorization result. It also needs a real project foreign-key
target before M3.4 implements complete project mappings and lifecycle. Existing
global sessions, organization memberships, scoped platform administration,
transaction-local PostgreSQL contexts, forced RLS, idempotency, and append-only
audit remain authoritative and must be extended in place.

Authority changes must be visible across Manager replicas without a
process-local cache or `LISTEN/NOTIFY` correctness dependency. A historical
authorization decision cannot authorize a delayed merge, secret use, deletion,
or administrative effect after revocation.

## Decision

### Minimal project root and role persistence

- Migration 7 creates the final `projects` identity root with UUIDv7 identity,
  direct organization ownership, creator, and UTC creation time. It exposes no
  public project-creation operation and contains no provider mappings, project
  lifecycle, readiness, settings, deletion, recovery, or setup behavior.
- M3.4 extends this table in place and must not create a second project identity
  model.
- A project-role assignment has a UUIDv7 ID, direct organization ID, composite
  foreign keys to one project and one organization-membership lifecycle,
  Operator/Developer/Viewer role, positive revision, and UTC timestamps. One
  membership has at most one assignment per project.
- Owners have implicit authority in every organization project and cannot have
  explicit assignments. Member-to-Owner promotion deletes and audits all
  explicit assignments atomically; later demotion restores none. Membership
  removal explicitly audits and deletes every assignment before membership
  deletion; no unaudited cascade implements the lifecycle.
- Suspended users cannot receive new or changed assignments. Existing
  assignments remain dormant. Re-admission after membership removal creates a
  new membership ID and cannot recover old access.

### Capability policy and authorization proofs

- Application policy uses semantic capabilities, not HTTP verbs, caller roles,
  or booleans. Its vocabulary covers platform and organization administration,
  project configuration, operational status, source-sensitive content, task
  actions, merge, credentials, secrets, audit, and export.
- Project roles are hierarchical: Operator includes Developer and Viewer;
  Developer includes Viewer. Owners receive every tenant/project capability.
  Platform Administrators receive declared capabilities only after normal
  authentication, current numeric GitHub-ID allowlist authorization, explicit
  scope selection, and required audit. An administrator does not gain authority
  on an ordinary tenant route unless independently a member.
- Authorization proofs are private-constructor generic values parameterized by
  sealed capability markers. Organization and project scopes are distinct,
  non-null types. Transports may request evaluation but cannot manufacture a
  proof, supply a role, or reuse a proof for another capability.
- Every evaluation validates the current active user, organization,
  membership, project ownership, and assignment or implicit Owner basis from
  PostgreSQL. Inaccessible resources are non-enumerating; UI state is never
  authorization.
- Viewer authority is an operational projection only. Source content,
  descriptions/comments, logs, diffs, attachments, evidence, prompts/output,
  validation output, artifact URLs, and actions use separate
  Developer-or-higher capabilities.

### Revision, revocation, and delayed effects

- Organizations gain a positive monotonically increasing
  `authorization_generation`. Each successful membership, organization
  suspension/reactivation, or project-role authority transaction increments it
  exactly once. User suspension continues to increment the existing user
  revision and revoke global sessions.
- Authorization evidence records actor, exact capability, typed scope,
  authorization basis, correlation, user revision, organization generation,
  basis revisions, and PostgreSQL acceptance time.
- Distinct ordinary and scoped-administrator current-authority ports reload all
  authority facts. The administrator path first repeats normal authentication
  and numeric-ID allowlist authorization to recreate its scoped context. A
  delayed high-impact effect accepts only the recheck result, never the earlier
  evidence. M2.4 proves this with a
  test-only delayed consumer and introduces no task, command, secret, deletion,
  merge, job, outbox, or provider behavior.
- M2.4 implements no authorization cache or SSE endpoint. Future caches and
  streams compare durable user and organization revisions, then fully
  reauthorize on change. Notifications may reduce latency later but cannot
  establish correctness.

### Administration, API, and audit

- Only Organization Owners and scoped Platform Administrators list or mutate
  assignments. Operators cannot administer authorization.
- Ordinary routes use `/api/v1/projects/{project_id}/roles`; scoped platform
  routes use
  `/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles`.
  Platform reads and mutations require the existing bounded reason and commit
  audit before protected data is returned.
- Role creation uses organization-scoped idempotency. Mutable assignments use
  strong revision ETags; PATCH/DELETE require `If-Match`. Lists use bounded,
  project- and audience-bound keyset cursors.
- Audit rows gain relational project attribution. Add/change/remove and every
  implicit revocation append safe role/revision metadata atomically with the
  authoritative mutation.
- A suspended organization denies ordinary project capabilities. A reasoned
  scoped administrator may inspect and repair memberships/role assignments for
  recovery but may not exercise operational, source, secret-use, or task-action
  capabilities until reactivation.

## Alternatives rejected

- A temporary authorization-subject table or unconstrained project UUID would
  weaken referential integrity and require a second identity migration.
- Pulling complete lifecycle/provider mappings into M2.4 would absorb M3.4.
- User-bound roles or dormant Owner assignments permit stale authority
  resurrection. Cascade-only or count-only audit loses per-project evidence.
- Runtime capability enums and role-specific operation contexts make
  wrong-capability reuse easier and couple operations to today's hierarchy.
- Per-project generations and an authorization event feed add premature
  locking/delivery policy. A single organization generation is conservative.
- Persisting generic grants invents later command storage; comparing an old
  generation without policy re-evaluation is not a current-authority check.
- A fixture-only role UI is not a usable product workflow.

## Consequences and follow-up

Authorization changes conservatively invalidate every decision in one
organization. Every request pays a PostgreSQL lookup in M2.4; this is an
intentional correctness cost. Composite keys and transaction ordering prevent
cross-organization swaps and race-dependent revocation.

M2.5 applies proofs to broader tenant repositories and safe projections. M3.4
extends the project root and increments the generation when project lifecycle
changes alter access. M4.6 implements SSE reauthorization. M5 and M8 persist
accepted evidence in their own intents and use current-authority rechecks.

## Verification

Evidence includes an exhaustive capability matrix; external-crate compile-fail
fact/evaluator/grant construction, stale-fact recheck, scope, and capability
tests; clean/version-6 upgrade migrations; exact grants, RLS, and catalog
checks; cross-parent and uniqueness failures; promotion, removal, re-admission,
audit atomicity, concurrent create/change/removal, and barrier-controlled actor
suspension tests; HTTP CSRF, non-enumeration, idempotency, ETag, cursor, reason,
and malformed-admin-cursor-before-project-lookup contracts; deterministic
generation; and independent-pool accept-then-downgrade/assignment-removal/
membership-removal exact-forbidden/no-effect simulations.

## Compatibility and rollback

Migrations 1–6 are immutable. Migration 7 is forward-only and is the current
unreleased M2.4 migration, so it may be amended until package acceptance.
Rollback is a forward fix or verified restore. Public capability codes, role
strings, errors, routes, and DTO fields are compatibility surfaces.

## Approval

The product owner approved these project-root, role lifecycle, invalidation,
typed authorization, delayed-recheck, route, audit, suspended-context, and
no-UI decisions in the M2.4 planning discussion before implementation.
