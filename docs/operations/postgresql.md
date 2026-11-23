# PostgreSQL provisioning, migration, and recovery

ADR-0006 defines the M1.4 ownership/RLS boundary, as partially superseded by
ADR-0016's Rust-owned business-logic decision. Linex supports PostgreSQL 18.6
and later PostgreSQL 18 minors. The Manager checks this range, the session
contract, installed migration history, role capabilities, object ownership,
grants, and forced RLS before reporting ready.

The current compatibility target is **schema 17**. Forward migration 17 adds the
[Plane delivery intake and processing queue](../development/plane-delivery-ingestion.md).
It reuses migration 16's shared identity ledger and project delivery references,
and migration 15's task and execution records. Migrations 1–16 and their executable
bindings remain frozen. The canonical schema-17 checks cover 65
forced-RLS product tables, 160 policies and the unchanged eleven policy-only
helper identities. No application-callable routine or business trigger is
introduced. The schema-8 figures below remain the historical M2R baseline.

## M2R transition and mandatory local reset

The detailed schema-8 catalog below describes the rewritten M2R database.
Application-callable routines and business triggers have been removed; the
remaining 11 user-defined routines are side-effect-free, policy-only RLS
helpers. M2R.3 qualification and its explicitly confirmed clean local
reset/bootstrap completed on 2026-09-09, so Milestone 3 may begin in the
implementation-plan order. The permanent routine/trigger boundary below
remains binding.

ADR-0016 authorizes migrations 1–8 to be rewritten in place because Linex has
not been deployed and every current database is disposable. During M2R, a
checksum mismatch with a database created from the old files is expected and
is not an upgrade case. The migration command acquires SQLx's database advisory
lock before inspecting history or applying a migration. It emits scoped reset
guidance only for a contiguous successful prefix of independently pinned
83647b5 checksums that diverges from the current baseline. Current/empty
histories continue normally; corrupt, failed, mixed, gapped, reordered, and
newer histories remain generic failures. Readiness never exposes this
classification and retains its exact public 503 body. Do not edit
`_sqlx_migrations`, preserve old checksums, or build a compatibility shim. For
the exact abandoned case, stop the local stack and use the explicitly
confirmed, project-scoped `make reset-local` workflow, then recreate it from
the rewritten migrations. This destroys the local Linex PostgreSQL and object
data and cannot be recovered through Linex.

M2R.3 now enforces exact filenames, regular-file types, raw SHA-384 bytes, and
the filename-to-version-to-embedded-Rust-source mapping for rewritten
migrations 1–8 through `tooling/checks/migration-freeze.mjs` and `make lint`.
Mutation, rename, removal, symlink/duplication/malformed aliasing, version
substitution, or swapped/alternate/inline executable binding fails with an
instruction to add migration 9 or later. The final local reset/bootstrap is
accepted, so the ordinary forward-only recovery rules in this document now
apply without exception.

## Ownership model

```text
operator/bootstrap login (database owner; never supplied to Manager)
  ├── deployment migration-login
  │     └── owns linex schema, migration history, tables, and functions
  ├── linex_runtime (fixed NOLOGIN capability role)
  │     └── receives static runtime object grants from migrations
  └── deployment runtime-login
        └── inherits only linex_runtime; SET and ADMIN options are false
```

The production service receives only its runtime URL. The migration URL is supplied only to an explicit deployment migration invocation. Linex never creates production databases, login roles, passwords, or certificate authorities.

## Operator bootstrap

Run bootstrap as the intended database owner or another explicitly controlled provisioning identity. Choose deployment-specific migration/runtime login names consisting only of PostgreSQL identifiers. Establish login passwords through the deployment secret facility; do not place them in a shell history or this repository.

The following illustrates the required PostgreSQL 18 role attributes with safe example names. Adapt database and login identifiers deliberately; migration SQL never interpolates them.

```sql
CREATE ROLE linex_runtime
    NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;

CREATE ROLE linex_migrator_prod
    LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOINHERIT;

CREATE ROLE linex_manager_prod
    LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;

GRANT linex_runtime TO linex_manager_prod
    WITH INHERIT TRUE, SET FALSE, ADMIN FALSE;

REVOKE ALL PRIVILEGES ON DATABASE linex_prod FROM PUBLIC;
GRANT CONNECT, CREATE ON DATABASE linex_prod TO linex_migrator_prod;
GRANT CONNECT ON DATABASE linex_prod TO linex_manager_prod;
```

Connect to `linex_prod` as its owner and run:

```sql
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
```

The migration-login must have no role membership. The runtime-login must have exactly the one membership above. `linex_runtime` must itself have no parent role. Do not grant runtime `TEMPORARY`, database/schema `CREATE`, object ownership, `SUPERUSER`, `BYPASSRLS`, `CREATEDB`, `CREATEROLE`, replication, or a settable path to another role. `manager migrate` fails when any of these invariants or the migration/runtime endpoint and effective-role separation cannot be proved.

## TLS and connection secrets

Production URLs require exactly one `sslmode=verify-full`. The host must match the certificate SAN and the complete issuing chain must reach a trusted root. Add `sslrootcert` to the URL when the root is not in the native trust store. Both runtime and migration paths configure SQLx `VerifyFull`; the integration suite verifies trusted-chain success, unknown-authority rejection, and hostname rejection.

Prefer mounted secret files:

```text
LINEX_DATABASE_URL_FILE=/run/secrets/linex-runtime-url
LINEX_DATABASE_MIGRATION_URL_FILE=/run/secrets/linex-migration-url
```

The service deployment must omit the migration setting. Production `serve` rejects its presence without opening the migration secret file. URL values and SQLx errors are not logged.

## Migration and rollout

The initial forward-only versions are:

1. `identity_tenant_foundation`: `linex.users`, `linex.organizations`, UUIDv7 checks, `timestamptz`, and forced default-deny organization RLS.
2. `rls_context_and_runtime_grants`: safe context functions, the organization policy, migration-history read access, and exact runtime grants.
3. `github_oauth_identity`: numeric GitHub identities, verified-email snapshots, one-time authorization/completion records, minimum sessions, pre-authentication rate limits, constraints, indexes, and exact runtime grants. Session cleanup is adapter-issued DML, so this version defines no purge routine.
4. `server_side_sessions`: invalidates unreleased schema-v3 sessions, pins inactivity policy and 32-byte CSRF state into new sessions, records bounded revocation/rotation lineage, and adds cleanup/user/replacement indexes. User serialization is an adapter-issued row lock, so this version defines no locking routine.
5. `retain_session_rotation_lineage`: preserves the occupied migration version as a transactional no-op. Its rotation-lineage rule is owned by typed Rust cleanup policy and independently constrained by the final session DELETE policy.
6. `organization_membership_administration`: extends global users with active/suspended lifecycle, completes organization attributes, and adds memberships, append-only audit, scoped idempotency, exact contexts/RLS/grants, direct expiry-scoped cleanup authority, and the composite membership identity/role key.
7. `project_roles_authorization_kernel`: adds the minimal project authorization root, Member-only project roles backed by a check and composite foreign key, organization authorization generations, project-attributed audit, and exact project/assignment RLS and grants. It defines no business routine or trigger.
8. `tenant_rls_safe_projections`: forces RLS over all product tables, installs final context/access helpers and projections, adds session cleanup/user-serialization policies, and completes the exact 11-helper/30-policy catalog without an email-admission routine.

Versions 1–7 are migratable internal upgrade boundaries but are not serve-compatible with the M2R binary, which supports exactly version 8. The integration suite proves every exact current prefix 1–7 upgrades through the embedded path. SQLx embeds the files, records SHA-384 checksums in `linex._sqlx_migrations`, wraps each file in a transaction, rejects dirty/missing/checksum-drifted history, and uses a PostgreSQL advisory lock. A second migration invocation waits and then validates the converged history. Version 6 requires the unreleased organization scaffold to be empty and fails transactionally otherwise; operators must inspect and safely reconcile such pre-release rows before a forward retry.

Version 4 intentionally revokes every schema-v3 session with reason
`schema_upgrade`. Linex was not publicly launched, so there is no lazy CSRF
compatibility mode: users sign in again after the upgrade. Outside the
ADR-0016 M2R rewrite, do not edit migrations 3 or 4. Treat the migration as an
authentication cutover and complete it before starting M2.2 replicas. If a
deployment needs uninterrupted browser sessions,
that is a new compatibility decision requiring product-owner approval and a
forward migration; do not weaken the v4 constraints.

Deployment order is:

1. Provision database, roles, role memberships, DNS, trust roots, and secret files.
2. Supply both URLs to a one-off invocation and run `make migrate` or `linex-manager migrate`.
3. Remove the migration URL from the service deployment.
4. Roll out `linex-manager serve` with only the runtime URL.
5. Require `/health/ready` to return 200 before routing traffic; `/health/live` is not a database gate.

Normal startup never invokes the migrator and never repairs, rewrites, skips, or downgrades migration history.

## Local Compose sequence

The local stack reuses the exact PostgreSQL 18.6 tag/digest from ADR-0006 and applies schema version 15. The local-only sequence is:

1. the official image initializes `linex_local` with a generated operator password on the internal `database` network, and its health check requires final loopback-TCP readiness rather than the temporary initialization server's Unix socket;
2. `postgres-bootstrap` waits for database health, bounds and retries only unavailable/lost database connections, idempotently creates/rotates only `linex_local_migrator` and `linex_local_manager`, establishes the fixed `linex_runtime` role and exact membership/grants, and exits successfully;
3. `manager-migrate` mounts separate runtime and migration URL secrets, waits for bootstrap success, runs the normal embedded migrator, and exits only after schema version 15 and the complete role/schema contract verify;
4. every Manager instance waits for migration success, mounts only the runtime URL, starts through the ordinary `serve` path, and must pass readiness before the stack is ready.

The bootstrap never models production provisioning: production owners, databases, login roles, passwords, and TLS roots remain operator-owned. Local PostgreSQL traffic is plaintext only inside the Compose-internal network and no database port is published. The M1.4 disposable integration suite remains the decisive runtime/migration `verify-full`, certificate-chain, and hostname test.

## Runtime session and RLS contract

The lazy pool has minimum zero connections, maximum 10 by default (`LINEX_DATABASE_MAX_CONNECTIONS`, range 1–100), a five-second acquisition timeout, ten-minute idle timeout, thirty-minute maximum lifetime, and test-before-acquire.

Every connection initializes:

```text
timezone=UTC
search_path=pg_catalog,linex
row_security=on
all linex.* authorization settings empty
```

Adapter repository code begins a transaction and installs one complete typed context with transaction-local `set_config(..., true)` before protected SQL. Valid schema-8 modes are `identity_bootstrap`, `user_self`, `tenant`, `platform_organization`, and `platform_global`. Identity bootstrap additionally requires exactly one closed operation (`oauth_protocol`, `identity_refresh`, `session_protocol`, or `rate_limit`) and forbids every tenant/admin setting. A user-self transaction can discover only that active user's own membership rows and corresponding organizations. The application first performs this narrow lookup and constructs an `OrganizationMemberContext` or `OrganizationOwnerContext` only after authoritative membership/role/organization-state authorization; only then can the adapter install tenant context. Platform authority is independently reconstructed from the authenticated user's current numeric GitHub identity and startup allowlist before either explicit platform scope is installed. Exact-email admission temporarily installs only the already-normalized complete email for the one bounded lookup and clears it before later statements. Missing, malformed, mixed, wrong-tenant, or stale settings reveal no protected rows and reject writes. Context returns to the empty session baseline on commit, rollback, statement failure, cancellation, and pooled reuse.

RLS is defense in depth. Application RBAC and audited creation of `TenantContext`/`PlatformAdminContext` remain mandatory. OAuth/identity/session/rate-limit tables are global in ownership semantics because login precedes organization selection and a user can later belong to multiple organizations, but schema 8 forces RLS on them and admits only their closed bootstrap or explicit global-administration operation. Runtime has direct `DELETE` on `linex.sessions`, but a restrictive policy admits a row only in valid `session_protocol` or `oauth_protocol` identity context and only when the exact lineage-aware PostgreSQL-time expiry predicate is true. `CleanupBatchSize` validates 1–1000. The adapter locks a deterministic, bounded mechanical candidate set with PostgreSQL time and `FOR UPDATE SKIP LOCKED`, decodes deadline/revocation facts, asks typed application policy which rows are eligible, and deletes only those IDs. Application policy removes absolutely expired rows and non-rotation inactive or revoked rows, but retains rotation ancestors until their shared absolute deadline so delayed logout can still follow replacement lineage. A database truth-table test proves that the restrictive DELETE policy accepts exactly the application-approved cases.

User serialization is direct `SELECT lifecycle_state FROM linex.users WHERE id = $1 FOR UPDATE`
inside the existing adapter transaction. The final permissive UPDATE policy exposes only a user
selected by `context_can_access_user(id)`; non-platform contexts cannot pass an UPDATE check, and
the existing platform-global lifecycle-column policy remains the sole mutation path. Session
issuance, OAuth handoff, rotation, user-wide invalidation, active-tenant entry, role work, and user
suspension all use the same row lock and typed state check. Authentication/current logout
additionally serialize on session rows. Code outside `linex-persistence-postgres` receives no raw
pool, transaction, or arbitrary SQL access.

### Schema 6 runtime grants and RLS

Schema 6 grants `linex_runtime` only:

- column-level `UPDATE (lifecycle_state, revision, updated_at, suspended_at)` on global `users`;
- `SELECT, INSERT, UPDATE, DELETE` on `organization_memberships`;
- append-only `INSERT` on `audit_events`;
- `SELECT, INSERT, DELETE` on platform and organization idempotency records;
- column-level `UPDATE (id)` on those two idempotency tables solely to permit row locking; and
- execute on `context_user_id()` and `current_user_is_member(uuid)`.

Existing organization `SELECT/INSERT/UPDATE/DELETE` and identity/session grants
remain as established by migrations 2–5. Public receives none of these table or
function privileges. Runtime owns no object, cannot assume the migration role,
cannot bypass RLS, and cannot update or delete an audit row. Idempotency DELETE
is constrained by both the ordinary actor/organization/operation policy and a
restrictive `expires_at <= transaction_timestamp()` policy. The column-only
UPDATE privilege is paired with a restrictive expired-row `USING` expression
and `WITH CHECK (false)`, so it permits `FOR UPDATE SKIP LOCKED` but cannot
change a row. Adapter cleanup is Rust-bounded to 1–1000 and repeats the bound in
SQL; logical replay eligibility is always capped at 24 hours.

Organizations, memberships, audit events, and both idempotency tables use
forced RLS. Organizations and memberships admit only the exact installed
user-self/tenant/platform scope. Ordinary tenant organization access additionally
requires active organization state. The fixed-search-path
`current_user_is_member(uuid)` membership predicate is `SECURITY INVOKER` in
schema 6 and remains so in schema 8; it does not bypass the caller's RLS view.
PUBLIC still has no table or function execution grant. Audit has an insert-only
policy whose actor and effective scope must equal context. Idempotency is
restricted to the exact actor/operation platform or organization scope. At
schema 6, global users, GitHub identities, verified-email snapshots, OAuth
state, rate limits, and sessions still relied on exact grants and narrow adapter
methods. Schema 8 supersedes that transitional posture.

### Schema 8 complete product-table RLS

Schema 8 enables and forces RLS on all fourteen product tables; only SQLx
migration history is excluded. Existing least-privilege table ACLs remain
unchanged and runtime additionally receives execute only on the six new
context/access functions. Public receives no relation or function privilege.
Policies target `PUBLIC` solely so forced RLS remains effective for
migration-owned trigger/function SQL invoked by runtime; ACLs still decide who
may access a relation or call a function. Explicit maintenance policies are
true only for the migration owner, which already has unavoidable DDL authority,
and false for runtime.

Human project selection requires an active user and active organization plus
either current Owner membership or the caller's current assignment to that
exact project. Owners can manage all project assignments; assigned Members can
read only their own assignment. The trusted Manager system actor can see
project/membership data only for one explicit active organization and cannot
read identity/bootstrap tables. Organization-scoped administrators are limited
to their exact selected organization, while platform-global mode cannot read
projects or project assignments. Suspended user-self/tenant contexts fail
closed; scoped administrators retain recovery access to a suspended
organization under the existing audited application path.

Verified-email admission is not a directory. The adapter takes an advisory lock
for the already normalized complete email, installs only that value in
transaction-local RLS context, and performs a parameterized exact join limited
to two accounts. Typed application policy rejects zero or two candidates before
any candidate user lock. The adapter locks the sole candidate, repeats the exact
query, and lets typed application policy accept only one unchanged active
result. Missing, ambiguous, refreshed, or suspended candidates return the same
nondisclosing failure; no prefix/partial query or directory method exists.
Readiness verifies the exact set of tables, columns, views, policies, policy commands/roles/
expressions, owners, relation/column ACLs, canonical function definitions/ACLs,
indexes, constraints, triggers, and all forced-RLS bits.

The migration-owned `context_user_is_active()` helper is the only new
`SECURITY DEFINER` function in schema 8. It has a fixed `pg_catalog` search
path, accepts no caller identifier, and returns one boolean for the exact
transaction-context user. Runtime-only execute and a runtime-targeted `users`
context policy let membership RLS reject a suspended/stale tenant actor without
creating recursive user/membership policy evaluation.

The canonical helper manifest fixes these final security modes; the repository
documentation contract compares every named row to the ADR-0016 policy:

<!-- postgres-helper-security-modes:start -->

| Helper identity                                             | Security mode      |
| ----------------------------------------------------------- | ------------------ |
| `linex.try_uuid_v7(text)/function`                          | `SECURITY INVOKER` |
| `linex.context_organization_id()/function`                  | `SECURITY INVOKER` |
| `linex.context_is_valid()/function`                         | `SECURITY INVOKER` |
| `linex.can_access_organization(uuid)/function`              | `SECURITY INVOKER` |
| `linex.context_user_id()/function`                          | `SECURITY INVOKER` |
| `linex.current_user_is_member(uuid)/function`               | `SECURITY INVOKER` |
| `linex.context_bootstrap_operation()/function`              | `SECURITY INVOKER` |
| `linex.current_user_is_owner(uuid)/function`                | `SECURITY INVOKER` |
| `linex.current_user_has_project_access(uuid,uuid)/function` | `SECURITY INVOKER` |
| `linex.context_user_is_active()/function`                   | `SECURITY DEFINER` |
| `linex.context_can_access_user(uuid)/function`              | `SECURITY INVOKER` |

<!-- postgres-helper-security-modes:end -->

### Transaction ordering and invariants

The stable protected-operation order is authenticated actor user row, then
organization row, actor membership when an Owner proof is needed, per-request
idempotency advisory lock before replay/mutation, target user row, target
membership row, project assignments sorted by `(project_id,id)`, and a session
row when needed. Exact-email admission takes its normalized-email advisory lock
before the candidate user. Verified-email refresh takes the GitHub numeric
advisory lock followed by sorted normalized-email locks, so admission and
replacement have one serial outcome without a cycle. Membership insert also
relies on unique `(organization_id,user_id)`; role assignment relies on the
Member-only check/composite foreign key.

All owner mutations count Owners while holding the organization and target
membership locks; no Owner removal or demotion, including by platform
administration, can commit with a zero count. Promotion/removal locks and audits
explicit project assignments before deleting them, then changes membership and
authorization generation in the same transaction. User-state changes take the
existing administrator-state advisory lock and then the target user row.
Suspension updates revision/state, revokes sessions, appends required audit, and
commits once. Session issue/rotation and OAuth finalization take the same target
user lock and require active state. These orders make suspension and role races
deterministic; reactivation never clears revocation. Organization suspension
locks only its organization row and therefore neither revokes global sessions
nor blocks another organization. Cleanup locks only deterministically ordered
eligible rows and skips a row held by another connection.

## M2R.3 catalog and plan qualification

The final source/live boundary is exact: 11 logical helper identities represented by 15
historical definitions; ten final `SECURITY INVOKER` helpers and the sole
`context_user_is_active()` `SECURITY DEFINER` helper; zero removable definitions; zero ordinary,
constraint, or event triggers; zero production/test Rust SQLx calls to user-defined routines; 30
final RLS policies; 45 relation privileges; six column privileges; 22 routine ACL changes; and
120 user-column attributes. The two plan-driven indexes bring the exact `linex` catalog to 63
relation/index objects and 48 `pg_index` rows. Readiness and the integration suite verify this
catalog, canonical policy/helper bodies, ownership, grants, RLS force state, and the absence of
all removed identities independently of source observations.

The M2R.3 planner audit uses analyzed representative-scale data without disabling sequential
scans. It proves these selections:

- `sessions_cleanup` for bounded session candidates;
- `platform_idempotency_expiry` and `organization_idempotency_expiry` for bounded oldest-expired
  candidate locking (the outer mechanical DELETE join may independently choose a sequential scan);
- `platform_idempotency_scope_unique` and `organization_idempotency_scope_unique` for exact-key
  expired replacement;
- `github_verified_emails_normalized_email`, followed by `users_pkey` and
  `github_identities_pkey`, for normalized-email admission;
- `users_pkey` and `organizations_pkey` for serialization locks;
- `organization_memberships_owners` for final-Owner counting;
- `project_role_assignments_membership_cleanup` for filter-and-order cleanup with no Sort node;
  and
- `organization_memberships_user_page` plus
  `project_role_assignments_membership_cleanup` for membership/current-user project access.

Before the normalized-email index was added, an independently seeded 50,000-row audit selected a
sequential scan and removed 49,999 rows by filter. The final
`(normalized_email,user_id)` index produces an index-only admission scan. The project-role cleanup
index is ordered `(organization_id,organization_membership_id,project_id,id)` to match the
authoritative `(project_id,id)` lock order after its equality prefix.

## Readiness failures

Readiness executes a fresh three-second-bounded check. It returns the public `not_ready` response for:

- connection or timeout failure;
- PostgreSQL older than 18.6, major older than 18, or PostgreSQL 19/newer;
- wrong UTC, search path, row-security, or effective/session-role state;
- unsafe login/capability attributes, membership, ownership, or database privileges;
- missing or excessive schema/table/function privileges;
- missing schema/history, failed records, pending versions, missing/unknown versions, checksum drift, or a newer schema;
- unexpected tables, sequences, columns/defaults, constraints, functions, ownership, policy, or RLS force state.

The HTTP response never distinguishes these cases. Internal logs use a bounded value-free category and do not include hostnames, usernames, URLs, SQL, driver text, bind values, or tenant data.

## Recovery and credential rotation

There are no down migrations. A failed transactional migration rolls back that file; earlier committed versions remain. Correct the cause and rerun. An interrupted connection releases its session advisory lock after PostgreSQL finishes/cancels the active statement and observes the disconnect, and the active transaction rolls back.

If readiness finds a newer database, deploy a binary whose compatibility interval includes it. Never delete history or attempt an automatic downgrade. If a committed migration's checksum differs, restore the expected migration binary/file or recover the database from a verified isolated backup; do not rewrite the checksum. The sole exception is an old disposable pre-M2R database covered by ADR-0016: destroy it with the scoped reset and recreate it rather than repairing its history.

For migration-login rotation, create a new equally constrained dedicated login, transfer ownership of the `linex` schema and every contained table, index, history object, and function under operator control, update the one-off migration secret, run `manager migrate` to verify the complete installation, then revoke/drop the old login. Do not leave mixed owners.

Any future destructive migration requires a separate ADR, a verified recovery point, and expand/contract sequencing where practical. Production backup automation, six-hour RPO/four-hour RTO proof, and quarterly restore rehearsal remain M9.6c work. Dropping the database/schema is allowed only in the M1.4 disposable test harness and the explicitly confirmed fixed-project M1.5 reset workflow.

## Disposable integration suite

`make test-integration` requires Docker and OpenSSL from the Nix shell. It first performs a bounded locked Manager build, then uses the digest-pinned official PostgreSQL 18.6 image, creates unique synthetic roles/database/container/network/temp files, runs a blank-database `serve` check, invokes `make migrate`, and executes the Rust migration/role/RLS/history/TLS contract. Building before the service-start deadline keeps the liveness assertion independent of cold CI compilation time. A Manager that exits or misses that deadline reports only bounded, credential-canary-checked startup output. The suite also runs unforced representative-scale plan assertions and every current migration prefix before executing all ten aggregate Rust database contract entry points. Each Rust database contract runs sequentially with its own five-minute deadline. The suite fails if Docker/PostgreSQL is unavailable or any expected case does not run. Its cleanup removes only that run's exact container, network, and temporary directory; it performs no prune or broad deletion.

`make compose-smoke` separately verifies the local bootstrap identities, exact ownership/grants/RLS catalog, schema version 17, migration-service gating, runtime-only Manager environment, readiness, zero-exit graceful PostgreSQL stop, restart without crash recovery, persistence, and exact isolated cleanup. It never substitutes for the TLS integration suite.

## M4.1 workflow rollout and recovery boundary

Apply migrations 15 and 16 once before rolling out schema-16 Managers. Older schemas
fail readiness; do not edit checksums, reset retained data, or roll back to an
unqualified binary. Workflow history has no runtime UPDATE/DELETE grant. A
reconstruction mismatch is a closed failure requiring investigation; this package
provides no automatic repair or purge command. Retain the definition, snapshot,
facts, assignments, result and correction chain together. M9.6a owns authorized
physical purge.

## M4.2 rollout

Apply migration 17 once before rolling out schema-17 Managers. Configure the
existing S3 credential family on each replica and verify the bucket is private.
Use the same database and private bucket across replicas. Without S3, the
Manager can verify setup requests but returns HTTP 503 for Plane callback
delivery. With S3, failed writes or database commits also return a non-success
response. Pending deliveries, leases and raw expiry work survive replacement
of a Manager process.

The Manager disables PostgreSQL JIT on its runtime connections. In the
disposable schema-17 runtime-role fixture a credential-policy count took
under 200 ms with JIT off, while compiling the same policy-expanded query
with JIT on exceeded the query deadline. RLS, grants and the migration
connection remain in force.

Migration 17 applies forward from schema 16. Its exact bytes and executable
binding join the migration freeze. Subsequent schema changes start at 18.
