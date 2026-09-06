# PostgreSQL provisioning, migration, and recovery

ADR-0006 defines the binding M1.4 database boundary. Linex supports PostgreSQL 18.6 and later PostgreSQL 18 minors. The Manager checks this range, the session contract, installed migration history, role capabilities, object ownership, grants, and forced RLS before reporting ready.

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
3. `github_oauth_identity`: numeric GitHub identities, verified-email snapshots, one-time authorization/completion records, minimum sessions, pre-authentication rate limits, bounded expired/revoked-session cleanup, constraints, indexes, and exact runtime grants.
4. `server_side_sessions`: invalidates unreleased schema-v3 sessions, pins inactivity policy and 32-byte CSRF state into new sessions, records bounded revocation/rotation lineage, adds cleanup/user/replacement indexes, and grants only the exact one-user locking function required for lifecycle serialization.
5. `retain_session_rotation_lineage`: replaces the bounded purge function so rotation ancestors remain available through their shared absolute deadline while other expired or revoked sessions remain eligible for cleanup.

Versions 1–4 are migratable upgrade boundaries but are not serve-compatible with the remediated M2.2 binary, which supports exactly version 5. SQLx embeds the files, records SHA-384 checksums in `linex._sqlx_migrations`, wraps each file in a transaction, rejects dirty/missing/checksum-drifted history, and uses a PostgreSQL advisory lock. A second migration invocation waits and then validates the converged history.

Version 4 intentionally revokes every schema-v3 session with reason
`schema_upgrade`. Linex was not publicly launched, so there is no lazy CSRF
compatibility mode: users sign in again after the upgrade. Do not edit migrations 3 or 4. Treat the migration as an authentication cutover and complete it before
starting M2.2 replicas. If a deployment needs uninterrupted browser sessions,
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

The local stack reuses the exact PostgreSQL 18.6 tag/digest from ADR-0006 and applies schema version 5. The local-only sequence is:

1. the official image initializes `linex_local` with a generated operator password on the internal `database` network;
2. `postgres-bootstrap` waits for database health, idempotently creates/rotates only `linex_local_migrator` and `linex_local_manager`, establishes the fixed `linex_runtime` role and exact membership/grants, and exits successfully;
3. `manager-migrate` mounts separate runtime and migration URL secrets, waits for bootstrap success, runs the normal embedded migrator, and exits only after schema version 5 and the complete role/schema contract verify;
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

Adapter repository code begins a transaction and installs one complete typed context with transaction-local `set_config(..., true)` before tenant SQL. Valid modes are tenant, platform organization, and platform global. Missing, malformed, mixed, or stale settings reveal no organization rows and reject writes. Context returns to the empty session baseline on commit, rollback, statement failure, cancellation, and pooled reuse.

RLS is defense in depth. Application RBAC and audited creation of `TenantContext`/`PlatformAdminContext` remain mandatory in M2.4. OAuth/identity/session/rate-limit tables are intentionally global because login precedes organization selection and a user can later belong to multiple organizations; they have exact runtime grants and are reachable only through narrow adapter methods. Runtime has no direct `DELETE` on `linex.sessions`; it can execute only `linex.purge_expired_sessions(integer)`, a migration-owned, fixed-search-path, `SECURITY DEFINER` function that rejects bounds outside 1–1000. It removes absolutely expired rows and non-rotation inactive or revoked rows, but retains rotation ancestors until their shared absolute deadline so a delayed logout can still follow replacement lineage. Session issuance invokes it with the fixed maximum bound.

M2.2 also grants runtime execute on `linex.lock_session_user(uuid)`. This
migration-owned, fixed-search-path `SECURITY DEFINER` function locks exactly one
existing user row and returns only a boolean; it cannot insert, update, delete,
or enumerate users. Public execution is revoked. The persistence adapter uses
the lock to serialize issuance, OAuth handoff, rotation, and user-wide
invalidation without granting runtime `UPDATE` on `linex.users`. Authentication
and current logout serialize on session row locks. The internal user-wide
helper accepts an adapter-owned transaction so M2.3 can atomically combine user
suspension and invalidation without exposing SQLx outside the adapter. Code
outside `linex-persistence-postgres` has no raw pool, transaction, or arbitrary
SQL access.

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

If readiness finds a newer database, deploy a binary whose compatibility interval includes it. Never delete history or attempt an automatic downgrade. If a committed migration's checksum differs, restore the expected migration binary/file or recover the database from a verified isolated backup; do not rewrite the checksum.

For migration-login rotation, create a new equally constrained dedicated login, transfer ownership of the `linex` schema and every contained table, index, history object, and function under operator control, update the one-off migration secret, run `manager migrate` to verify the complete installation, then revoke/drop the old login. Do not leave mixed owners.

Any future destructive migration requires a separate ADR, a verified recovery point, and expand/contract sequencing where practical. Production backup automation, six-hour RPO/four-hour RTO proof, and quarterly restore rehearsal remain M9.6c work. Dropping the database/schema is allowed only in the M1.4 disposable test harness and the explicitly confirmed fixed-project M1.5 reset workflow.

## Disposable integration suite

`make test-integration` requires Docker and OpenSSL from the Nix shell. It first performs a bounded locked Manager build, then uses the digest-pinned official PostgreSQL 18.6 image, creates unique synthetic roles/database/container/network/temp files, runs a blank-database `serve` check, invokes `make migrate`, and executes the Rust migration/role/RLS/history/TLS contract. Building before the service-start deadline keeps the liveness assertion independent of cold CI compilation time. A Manager that exits or misses that deadline reports only bounded, credential-canary-checked startup output. The suite fails if Docker/PostgreSQL is unavailable or if exactly one aggregate contract entry point does not run. Its cleanup removes only that run's exact container, network, and temporary directory; it performs no prune or broad deletion.

`make compose-smoke` separately verifies the local bootstrap identities, exact ownership/grants/RLS catalog, schema version 5, migration-service gating, runtime-only Manager environment, readiness, zero-exit graceful PostgreSQL stop, restart without crash recovery, persistence, and exact isolated cleanup. It never substitutes for the TLS integration suite.
