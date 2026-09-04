# ADR-0006: PostgreSQL ownership, migrations, and row-level security

- Status: Accepted
- Date: 2026-09-04
- Deciders: Linus Thorsell
- Spec references: Sections 3, 5.3, 6.3, 6.7, 21.1, 21.3, 23–26
- Work packages: M1.4, M2.1, M2.3–M2.5, M9.6b–M9.6c

## Context

M1.4 introduces Linex's first authoritative PostgreSQL state and therefore fixes a security and persisted-compatibility boundary. Tenant isolation must remain effective when application filtering is defective, migration credentials must not enter the service path, replicas must never race automatic migrations, and a binary must reject a database whose history or privileges it cannot verify.

The database boundary also needs a small schema that proves UUIDv7, UTC timestamp, role ownership, row-level-security, and pooled transaction-context behavior without prematurely implementing OAuth, memberships, RBAC, organization management, or business repositories owned by Milestone 2 and later work.

## Decision drivers

- Fail closed for missing, malformed, stale, or mismatched tenant and administrator database context.
- Keep schema ownership and migration authority out of the runtime service identity.
- Make migrations deterministic, forward-only, concurrent-invocation safe, and independently verifiable.
- Preserve ADR-0005's verified production TLS and hostname checks in the actual driver configuration.
- Keep SQLx and PostgreSQL types inside a hexagonal persistence adapter.
- Provide reproducible real-PostgreSQL verification without implementing the M1.5 development Compose stack.

## Considered options

### Option A — Runtime-owned schema with automatic startup migration

Let every Manager replica own tables and run pending migrations before serving. This is operationally convenient but gives the runtime identity an RLS ownership bypass, exposes migration authority to every replica, and makes rollout correctness depend on migration races.

### Option B — Dynamically named runtime role in migration SQL

Interpolate each deployment's runtime-login into migrations. This avoids a capability role but makes migration bytes deployment-specific, complicates checksum verification, introduces identifier interpolation, and makes exact grants harder to audit.

### Option C — Separate owner and runtime identities with a fixed capability role

Use a deployment-specific migration-login as the direct owner, a fixed non-login `linex_runtime` capability role with static grants, and a deployment-specific runtime-login that can inherit but cannot assume that capability role. Run migrations only through the explicit command and verify the installed schema on service readiness.

## Decision

Select Option C.

### Versions and adapter boundary

- Support PostgreSQL `18.6` and later PostgreSQL 18 minors. Reject older 18 minors and every other major. The reproducible integration image is PostgreSQL `18.6-trixie`, pinned by manifest digest.
- Use exact SQLx `0.9.0` with default features disabled and only `migrate`, `postgres`, `runtime-tokio`, `time`, `tls-rustls-ring-native-roots`, and `uuid` enabled.
- Add `linex-persistence-postgres`. The dependency direction is Manager to persistence adapter to application/domain, with application to domain and no reverse dependency.
- SQLx pools, connections, transactions, migrations, errors, and PostgreSQL payload shapes remain private to the adapter. Outer layers receive opaque connection options and safe readiness/migration classifications, never raw SQL or executor access.
- SQL statement logging is disabled. Database URLs, credentials, bound values, tenant content, and raw driver errors are neither formatted nor traced.

### Database, schema, and role ownership

- An operator/bootstrap identity owns the database and provisions login roles. The Manager never creates a production database, login role, or password.
- A deployment-specific migration-login owns the `linex` schema, `linex._sqlx_migrations`, Linex tables, policies, and functions. It is not superuser and has no `BYPASSRLS`, `CREATEDB`, `CREATEROLE`, or replication privilege.
- `linex_runtime` is a fixed `NOLOGIN` capability role with no privileged attributes. Migrations grant it a static, audited set of object privileges.
- A deployment-specific runtime-login receives direct database `CONNECT` and membership only in `linex_runtime`, with `INHERIT TRUE`, `SET FALSE`, and `ADMIN FALSE`. It owns no Linex object and has no privileged attribute or membership capable of equivalent authority.
- Revoke public database connection/temporary privileges and public-schema creation. Linex objects are schema-qualified; sessions use `search_path = pg_catalog, linex`.
- `manager migrate` requires both URLs, verifies that their parsed host/socket, port, and database match, connects through both identities, and fails unless their session/effective roles are distinct and the complete role/ownership/grant contract is safe.
- Production `manager serve` requires only the runtime URL and rejects configured migration credentials. The service never invokes migration code.

### Migration and schema compatibility

- SQL migrations are explicit, embedded in the binary, forward-only, and transaction-wrapped wherever PostgreSQL permits. No down migrations are shipped.
- SQLx's PostgreSQL migration lock remains enabled. Concurrent explicit migration invocations wait and converge; interrupted sessions release the lock and roll back the active migration transaction.
- The initial history has version 1 for identity/tenant tables and version 2 for context functions, grants, and organization RLS. Version 1 is a supported migration input but not a serve-compatible schema.
- The M1.4 binary's supported minimum and maximum are both version 2. Readiness rejects an absent/unreachable database, unsupported server, invalid session, insecure role or object state, missing/uninitialized history, a recorded failed migration, unknown/missing versions, pending migrations, checksum drift, and newer migrations.
- Runtime never repairs, rewrites, migrates, downgrades, or ignores migration history.
- Any later destructive migration requires a separate ADR, a verified recovery point, and expand/contract sequencing where practical.

### Initial relational foundation

- `linex.users` contains an application-generated UUIDv7 primary key and a required `timestamptz` creation time. It is global identity scaffolding and has no runtime grant in M1.4; M2.1 owns its access behavior.
- `linex.organizations` contains an application-generated UUIDv7 primary key and required `timestamptz` creation time. Its ID is direct tenant ownership for the organization root and is the smallest production table that can prove tenant and platform RLS.
- Both ID constraints use PostgreSQL 18's built-in UUID version inspection and reject every non-v7 value without a nonstandard extension. Neither IDs nor timestamps have database defaults.
- Add no GitHub identities, sessions, memberships, roles, organization-management state, projects, business repositories, synthetic RLS-test table, or sequence.

### Database authorization context and RLS

- Enable and force RLS on every tenant-owned table. A table with no valid policy result reveals no rows and accepts no writes.
- Tenant operations require the application `TenantContext`. Platform operations require `PlatformAdminContext` with explicit `Global` or `Organization` scope. There is no nullable organization, caller-provided administrator boolean, or arbitrary scope string API.
- The adapter begins a transaction and installs the complete context before tenant SQL using parameterized transaction-local `set_config(..., true)`. It exposes only context-bound repository methods, not its pool or an unrestricted transaction callback.
- Database context modes are exactly `tenant`, `platform_organization`, and `platform_global`. Irrelevant context settings are cleared whenever a mode is installed. Context validation requires a complete canonical UUIDv7 combination and safely returns false for missing or malformed settings rather than raising a cast error.
- Tenant mode accesses only its organization. Platform-organization mode accesses only its selected organization. Valid platform-global mode can select, insert, update, and delete organization rows. Platform context remains an application authorization and audit result; RLS is defense in depth and does not replace M2.4 RBAC.
- Transaction-local context must disappear after commit, rollback, query error, cancellation, and pooled connection reuse.

### Runtime connection and readiness

- The runtime pool is lazy with minimum zero connections, configurable maximum `10` by default in range `1..=100`, five-second acquisition timeout, ten-minute idle timeout, thirty-minute maximum lifetime, and test-before-acquire enabled.
- Connection initialization sets UTC timezone, constrained search path, `row_security=on`, a safe application name, and empty Linex context settings.
- Every readiness request performs a fresh read-only check bounded to three seconds. It verifies connectivity, PostgreSQL version, effective runtime role, session settings, exact schema compatibility, ownership, runtime capabilities, grants, and forced RLS.
- Liveness remains independent. Every database failure maps to the existing public `503 {"status":"not_ready"}` without database detail.
- Production runtime and migration options set SQLx `sslmode=verify-full` and preserve certificate-chain and hostname validation. Both paths receive live TLS contract tests.

### Reproducible test infrastructure

- `make test-integration` starts the pinned official PostgreSQL image through a dedicated bounded harness, not Compose. `make test` includes it.
- The harness uses synthetic credentials/data and uniquely named disposable containers, networks, databases, roles, and temporary paths. Cleanup removes only exact resources created by that run and never prunes Docker globally.
- Missing Docker, failed PostgreSQL startup, failed cleanup, or zero executed database cases fails the target visibly.
- An ephemeral root/intermediate/server certificate chain proves successful trusted hostname validation and negative unknown-authority and wrong-hostname behavior for both runtime and migration options.

## Consequences

### Positive

- Compromise of the ordinary Manager database identity does not provide schema ownership, migration-history writes, or an RLS bypass.
- Migration bytes and checksums are deployment-independent while logins can be rotated per deployment.
- Readiness supplies a deterministic deployment fence without making replicas migrators.
- Transaction-scoped typed contexts reduce accidental cross-tenant access and pooled-session leakage.
- The initial schema is useful to later identity/tenant packages without prematurely implementing their behavior.

### Negative and residual risk

- Operators must provision roles, certificates, and database privileges correctly before migration.
- A runtime role can set user-defined PostgreSQL settings. Isolation therefore also depends on preventing raw SQL/pool access outside reviewed adapter methods; RLS alone is not an authorization boundary against arbitrary application SQL.
- The migration-login owns tenant tables and can alter or disable their forced RLS before accessing them; it is therefore an offline deployment credential, not a service credential.
- Database owners, superusers, and compromised PostgreSQL infrastructure remain inside the trusted operational boundary.
- Supporting only schema version 2 prevents rolling a M1.4 binary across a future migration until a later change deliberately widens the compatibility interval.

### Follow-up

- M1.5 may automate role/bootstrap behavior only for its local Compose database.
- M2.1 extends global identity schema and defines reviewed user access.
- M2.3 adds organization lifecycle and membership state; M2.4 performs application RBAC; M2.5 adds context-bound repositories and RLS to later tenant tables.
- M9.6b expands production rollout procedures and M9.6c supplies full backup/restore automation and rehearsal evidence.

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| CORE-01, DATA-03–DATA-04 | Initial migrations | UUIDv7 rejection, `timestamptz` catalog/UTC tests, exact tables/constraints/indexes |
| ARCH-05, ARCH-07 | Adapter crate and Cargo policy | Exact dependency graph; SQLx/pool/transaction containment checks |
| DATA-01, T02 | Role verification, forced RLS, context functions | Ownership/attribute/ACL attacks; tenant/platform/no-context matrix; pooled context tests |
| DATA-02 | Typed context-bound adapter seams | Compile/API checks rejecting nullable IDs, booleans, strings, and raw executors |
| OPS-01, T22 | Secret handoff, options, readiness projection | TLS/hostname contracts and URL/credential/error/tracing canaries |
| T27 | Migrator and compatibility checker | Clean/upgrade/concurrent/interrupted migration and every incompatible-history state |

## Compatibility and rollback

Migrations never run on `serve` and never run backward. A failed transactional file rolls back while prior versions remain. Recovery corrects privileges or code and reruns forward. A newer schema requires a compatible newer binary; no automatic downgrade or history rewrite occurs.

Migration-login rotation transfers ownership of the `linex` schema and all contained objects to the replacement login under operator control, verifies the result with `manager migrate`, then revokes the old login. A future destructive change requires a separately verified backup/restore point. Dropping and recreating the database is permitted only for the disposable integration and future local-development environments, never as production rollback.

## Approval

Linus Thorsell approved these PostgreSQL compatibility, role ownership, migration, RLS authority, runtime, and test-infrastructure decisions in the M1.4 implementation plan on 2026-09-04.
