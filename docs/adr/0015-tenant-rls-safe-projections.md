# ADR-0015: Tenant RLS, safe projections, and resource authorization seams

- Status: Accepted
- Date: 2026-09-07
- Deciders: Product owner and implementation owner
- Spec references: Sections 4.4–4.5, 5.3, 6.3, 6.7, 17–18, 24–25
- Work packages: M2.5, with extension points for M4.4, M4.6, and M7.5

## Context

M2.4 established current, sealed, capability-specific project authorization,
but its persistence ports still combine ordinary and platform operations. Its
project RLS also lets any organization member see every project. Global
identity/session tables use narrow adapters and grants but do not yet fail
closed under forced RLS. Later object and stream consumers need to resolve
ownership from authoritative persistence and reauthorize after revocation
without pulling task, artifact, object-storage, or SSE transports into M2.5.

## Decision

### Access planes and repositories

Existing data is assigned to closed access planes: unauthenticated identity
bootstrap, authenticated user-self, ordinary tenant, project-scoped, scoped
platform administration, or platform-global administration. Ports for those
planes are distinct. Platform ports always require `PlatformAdminContext` with
an exact global or organization scope; no ordinary port contains a platform
method, nullable organization filter, administrator boolean, or untyped mode.

OAuth protocol state and rate-limit buckets are bootstrap-only. Sessions are
bootstrap/self data with a narrow global invalidation path. Users and GitHub
identity rows are bootstrap/self data and may be projected only for current
members or explicit platform operations. Verified-email rows are never a
tenant directory; exact-email admission remains a bounded, nondisclosing
operation. Organizations and memberships support self discovery, ordinary
tenant access, and explicit administrative scopes. Projects and assignments
are project-scoped or organization-admin data; platform-global mode cannot
read them. Audit remains append-only through its authorized transaction.

The complete current table/operation classification is:

| Table                              | Allowed access plane and repository operations                                                                                                                                                                                                                                                                           |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `users`                            | unauthenticated identity bootstrap `resolve_and_refresh`; authenticated user-self active/current-identity checks; ordinary tenant exact current-member or transient exact-email admission joins; scoped administration exact-organization member/admission joins; platform-global audited user read/lifecycle transition |
| `github_identities`                | unauthenticated identity bootstrap refresh; authenticated `AuthenticatedIdentityRepository::get_current`; ordinary/scoped tenant member or exact-email projections; platform-global audited user projection                                                                                                              |
| `github_verified_emails`           | unauthenticated identity-bootstrap snapshot replacement; ordinary tenant, scoped administration, or global organization-creation admission only through `eligible_user_by_verified_email` bound to one transient exact normalized email; never list/search                                                               |
| `oauth_authorization_attempts`     | unauthenticated `OAuthAttemptStore::{create,claim}` and `OAuthCallbackFinalizer` through `oauth_protocol` bootstrap only                                                                                                                                                                                                 |
| `oauth_completion_results`         | unauthenticated/non-authorizing `OAuthCompletionStore::{create,consume}` and callback finalization through `oauth_protocol` bootstrap only                                                                                                                                                                               |
| `sessions`                         | session-protocol issue/authenticate/renew/rotate/logout/invalidation and OAuth finalization; platform-global user suspension may invoke the existing transactional user-wide invalidation seam; no tenant repository access                                                                                              |
| `oauth_rate_limit_buckets`         | unauthenticated `PreAuthRateLimiter::check` through `rate_limit` bootstrap only                                                                                                                                                                                                                                          |
| `organizations`                    | authenticated user-self list/authorization; `TenantOrganizationRepository` exact-tenant reads/Owner rename; `PlatformOrganizationAdministrationRepository` exact scoped read/lifecycle/rename; `PlatformGlobalAdministrationRepository` list/create                                                                      |
| `organization_memberships`         | authenticated user-self list/authorization; ordinary exact-tenant member list and Owner add/change/remove; scoped administrator list/add/change/remove; platform-global organization/first-Owner creation only                                                                                                           |
| `audit_events`                     | append only inside already-authorized ordinary, scoped-administrator, or global-administrator read/mutation transactions; no current public read repository                                                                                                                                                              |
| `platform_idempotency_records`     | platform-global organization creation only                                                                                                                                                                                                                                                                               |
| `organization_idempotency_records` | ordinary tenant Owner membership/project-role mutations and their exact organization-scoped administrator counterparts                                                                                                                                                                                                   |
| `projects`                         | `ProjectAuthorizationRepository` and `ProjectProjectionRepository` for current Owner/assigned-member project scope; `PlatformProjectAuthorizationRepository` for exact organization-scoped administration; never platform-global                                                                                         |
| `project_role_assignments`         | current assignment lookup and own projection for assigned members; full current-organization management through `ProjectRoleRepository` for Owners or `PlatformProjectRoleRepository` for exact scoped administrators; never platform-global                                                                             |

The corresponding port split is structural. OAuth/session/rate-limit and
`IdentityBootstrapRepository` operations are bootstrap; current identity and
`UserSelfTenancyRepository` are authenticated self; ordinary tenant mutations
live only on `TenantOrganizationRepository`; project authority/projections and
role management live only on their ordinary project ports; organization-
scoped and global platform operations live on different platform traits. No
single `TenancyRepository` remains in the Manager dependency graph.

### PostgreSQL policy

Migration 8 enables and forces RLS on every product table. `_sqlx_migrations`
is migration metadata, not product state, and remains readiness-readable only.
Identity bootstrap uses a closed transaction-local operation discriminator.
Every other context rejects that setting. Missing, malformed, mixed, stale, or
pooled settings fail closed without cast errors.

A human may see a project only while active and either a current Owner of its
active organization or assigned to that exact project through the current
membership row. An assigned member sees only their own assignment; Owners may
manage all assignments. The trusted Manager system actor remains constrained
to one explicit active organization and does not gain identity/bootstrap or
platform access. A platform administrator must select the exact organization
before project access.

RLS is defense in depth. The runtime role can set user-defined settings, so raw
SQL and pool access remain confined to the PostgreSQL adapter and every adapter
operation must enter through a reviewed typed context installer.

Policies are declared for `PUBLIC` because forced RLS also applies when
migration-owned trigger/function SQL executes under the invoking runtime role;
relation and function ACLs remain the least-privilege gate for runtime access.
Separate owner-maintenance policies name the migration owner explicitly for
installation verification, fixtures, and unavoidable owner operations. They
grant no effective authority the owner does not already possess through DDL,
and are false for the runtime login. Readiness verifies every policy command,
role target, expression shape, table ACL, function ACL, owner, and forced-RLS
bit exactly.

The one schema-8 definer helper, `context_user_is_active`, has a fixed
`pg_catalog` search path, no arguments, and returns only whether the exact
transaction-context user is currently active. Its execute grant is runtime-
only. Keeping the `users` context policy targeted to `linex_runtime` and the
migration-owner maintenance policy separate lets membership RLS perform this
fresh suspension check without recursive user/membership policies or broader
user visibility.

### Projections and resource authorization

Viewer-safe and Developer-or-higher project projection types are physically
distinct. Viewer queries select only operational fields and never deserialize
source-bearing columns into a full object before hiding them. The initial real
Viewer response contains the existing project identifier and creation time.

Object and subscription contracts consume the M2.4 sealed grants. Callers
provide only an opaque resource identifier; an authoritative resolver derives
the organization and project. Operational access requires the Viewer
capability while source-bearing access requires an exact Developer-minimum
capability. Accepted stream/object authorization can be freshly rechecked
against current user, organization, membership, project, assignment, and
authorization-generation state. Initial hidden resources are not found;
revoked accepted access becomes forbidden.

M2.5 adds no object bytes, S3 adapter, presigned URL, task/event persistence, or
live SSE endpoint. M4.6 and M7.5 attach their real persisted resource resolvers
and transports to these contracts and repeat the cross-tenant tests.

### Tenant jobs

An application tenant-job envelope always owns a private-constructor scope
containing a non-optional organization ID and correlation ID. Authorized human
jobs derive it from a sealed tenant/project grant. Trusted Manager construction
is crate-private until an application operation genuinely needs it. M2.5 does
not define a durable job row, payload version, queue, lease, priority, retry,
fence, or idempotency policy; M4.4 owns those persisted decisions.

## Consequences

The larger number of narrow traits and transactions is intentional: ordinary
callers cannot accidentally receive a cross-tenant method, and Viewer data
cannot acquire protected fields through runtime filtering. Identity bootstrap
still trusts reviewed adapter code, but forced RLS, closed modes, exact grants,
and source-boundary checks make accidental ambient access fail closed.

Project policy joins add cost. Supporting indexes and representative query-plan
tests are required. Authorization-generation comparisons may reduce needless
work but never replace a fresh PostgreSQL authorization check.

## Compatibility and rollback

Migrations 1–7 are immutable. Migration 8 is forward-only and is the current
unreleased M2.5 migration. Schema-7 and schema-8 binaries are intentionally not
serve-compatible; deployment runs the explicit migrator before starting the
M2.5 binary. A deployed failure is corrected by a new forward migration or a
verified restore, never by rewriting migration history.

The additive project operational endpoint and DTO are public compatibility
surfaces under ADR-0004. Future fields may be added compatibly, but protected
fields require a separate Developer-or-higher response and operation.

## Verification

Required evidence includes clean and schema-7 upgrades; repeated/concurrent
migration; exact ownership/ACL/RLS/policy/function/index/constraint catalogs;
direct runtime attacks; every malformed/stale/mixed context; commit, rollback,
error, cancellation, and pool reuse; the full role/projection matrix;
cross-tenant and guessed-ID API/database/object/subscription tests; fresh
revocation checks; Viewer JSON snapshots and forbidden-field scans; and
external compile failures for forged contexts, scopes, grants, projections,
resource ownership, and tenant-job scope.

## Approval

The product owner approved these decisions in the M2.5 plan before
implementation.
