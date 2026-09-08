# ADR-0016: Rust-owned business logic and pre-deployment migration rewrite

- Status: Accepted
- Date: 2026-09-08
- Deciders: Linus Thorsell
- Spec references: Sections 5.2–5.3, 6.1–6.3, 6.7, 17, 21.1, 25.1–25.2, 27, and 33
- Work packages: M2R.1–M2R.3; binding on M3–M10
- Supersedes in part: ADR-0006, ADR-0009, ADR-0010, ADR-0011, ADR-0012, ADR-0014, and ADR-0015

## Context

Milestones M1.4 through M2.5 established PostgreSQL as authoritative durable
state, separate migration/runtime roles, forced tenant RLS, transaction-local
contexts, sessions, identity, tenancy, idempotency, and project authorization.
Those packages also accumulated application-callable PostgreSQL routines and
business-invariant triggers. Rust persistence adapters now invoke database
functions for user locking, session cleanup, expired idempotency replacement,
and related operations. Other routines perform exact-email admission and
project-role validation, while a broader set of helper functions implements
RLS predicates.

The resulting behavior is correct and extensively tested, but important
application behavior is split between Rust and migration-owned PL/pgSQL/SQL.
That split makes the system harder for developers and implementation agents to
read, change, type-check, unit test, and trace through one control flow. If it
continues into task orchestration, jobs, outboxes, workers, and provider
effects, later milestones will compound the cost.

Linex has not been deployed. No existing database or migration checksum is a
compatibility surface, and all local/CI data is disposable. This is the least
costly point at which to establish a durable ownership rule and rewrite the
unreleased migration baseline.

## Decision drivers

- Make one Rust control flow the readable source of business behavior.
- Preserve PostgreSQL authority, atomicity, multi-replica correctness, RLS,
  least privilege, and relational integrity.
- Prevent later task/worker/provider workflows from becoming stored-procedure
  systems.
- Keep decisions unit-testable without requiring PostgreSQL while retaining
  real-database concurrency and isolation proof.
- Use the absence of deployed data to avoid a permanent transitional schema or
  compatibility layer.
- Keep the migration review bounded and make the reset requirement impossible
  to mistake for a production upgrade path.

## Decision

### Ownership boundary

Rust owns all business behavior:

- Domain code owns values, invariants that can be evaluated without I/O,
  authorization policy, transition legality, and deterministic decisions.
- Application services own use-case sequencing, current-authority checks,
  idempotency semantics, retry/cleanup policy, and creation of durable intent.
- The PostgreSQL adapter owns persistence mechanics: parameterized queries,
  explicit transactions, `SELECT ... FOR UPDATE`, advisory transaction locks,
  compare-and-swap DML, bounded `DELETE ... RETURNING`/CTE statements,
  `FOR UPDATE SKIP LOCKED`, and reads of PostgreSQL-observed UTC time.
- A transaction may still express an atomic conditional write in SQL. Moving
  ownership to Rust does not require loading rows into memory, weakening locks,
  replacing constraints, or making correctness process-local.

PostgreSQL remains authoritative for committed structured state and the durable
coordination substrate. It owns tables, indexes, foreign keys, uniqueness,
checks, exclusion constraints, grants, forced RLS, and migration history. It
does not expose a callable business-service API.

### Stored routine and trigger policy

Production Rust MUST NOT call a user-defined PostgreSQL function or procedure.
Stored routines and triggers MUST NOT own validation policy, authorization
decisions, state transitions, idempotency behavior, cleanup policy, scheduling,
or orchestration.

Small SQL helper functions are permitted only when used exclusively from RLS
policies and when inlining would materially reduce reviewability or create
recursive RLS evaluation. Every permitted helper must:

- be explicitly named in a migration/readiness/test allowlist;
- be side-effect-free and contain no DML, dynamic SQL, exception-driven
  business branching, or provider/domain transition;
- return only context parsing or an access predicate, never tenant content;
- use a fixed safe search path and least-privilege execution grants;
- be `SECURITY INVOKER` unless a documented RLS-recursion case requires
  `SECURITY DEFINER`; and
- have adversarial catalog, malformed-context, cross-tenant, and direct-call
  tests appropriate to its privilege level.

RLS helpers duplicate a minimum database isolation predicate; they do not
replace the Rust authorization decision. Production Rust source is checked to
ensure it does not invoke them directly. A new helper or any other stored
routine/trigger requires an owner-approved superseding ADR.

The initial disposition of the schema-8 routine catalog is:

| Disposition                                                                                   | Existing routines                                                                                                                                                                                                                                                                                                                                                                             |
| --------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Remove; replace with explicit Rust-owned adapter locking/DML/query operations                 | `lock_session_user(uuid)`, `purge_expired_sessions(integer)`, `purge_expired_platform_idempotency(integer)`, `purge_expired_organization_idempotency(integer)`, `delete_expired_platform_idempotency(uuid, bytea)`, `delete_expired_organization_idempotency(uuid, uuid, bytea)`, `delete_expired_project_role_idempotency(uuid, uuid, text, bytea)`, `eligible_user_by_verified_email(text)` |
| Remove; replace with Rust-owned transactions and declarative constraints                      | `enforce_assignable_project_membership()` and `enforce_owner_has_no_project_assignments()` plus their two triggers                                                                                                                                                                                                                                                                            |
| Maximum candidate RLS-only allowlist; retain only if M2R proves the helper is still necessary | `try_uuid_v7(text)`, `context_organization_id()`, `context_user_id()`, `context_bootstrap_operation()`, `context_is_valid()`, `can_access_organization(uuid)`, `current_user_is_member(uuid)`, `current_user_is_owner(uuid)`, `current_user_has_project_access(uuid, uuid)`, `context_user_is_active()`, `context_can_access_user(uuid)`                                                      |

Replacement definitions from migrations 5, 6, and 8 are the same logical
routine disposition, not additional allowlist entries. M2R may reduce or inline
the RLS candidate set. It must not retain a listed removal target or add a name
to the candidate set without updating this decision through the ADR process.

The two current project-role trigger functions will be removed. Their
structural guarantees should use composite foreign keys, uniqueness/checks, or
another declarative schema shape where practical. Any remaining cross-row
business rule, including final-Owner preservation, is evaluated in Rust and
committed under an explicit serialized lock order. Concurrency tests must prove
the same invariant against multiple connections.

### Migration of existing operations

M2R replaces the legacy routine calls without changing public behavior:

- user/session serialization becomes explicit adapter `SELECT ... FOR UPDATE`
  within the enclosing Rust-owned transaction;
- bounded session and idempotency cleanup becomes parameterized CTE/DML issued
  by Rust, with bounds validated by Rust and database-side limits retained;
- exact expired-key replacement remains under the existing per-key advisory
  transaction lock, but the conditional delete is ordinary parameterized SQL;
- exact-email admission becomes a narrow adapter query entered only through
  the existing typed context and nondisclosing application operation;
- project-role assignability and Owner promotion/removal ordering use Rust
  operations plus declarative relational constraints; and
- compatibility/readiness inspects catalog state rather than calling a helper
  as an application operation.

PostgreSQL transaction time remains authoritative wherever the specification
requires server-observed time. Rust selects or uses it within the relevant DML;
it does not substitute the process clock.

### One-time pre-deployment migration rewrite

Migrations 1–8 may be rewritten in place during M2R while retaining their
version structure and logical historical ordering. This is a one-time
pre-deployment exception to the normal immutable-migration rule. The rewritten
set is one coherent unreleased baseline, not an upgrade path from the abandoned
checksums or schema.

All existing local, development, and CI databases created from the old files
must be destroyed through the repository's scoped reset workflow and recreated
from the rewritten baseline. Tests may still exercise upgrades between versions
of the rewritten baseline, but no test or compatibility shim may imply support
for an old schema/checksum. M2R acceptance freezes migrations 1–8. From that
point onward, every correction is a new forward migration and deployed data is
never reset as an upgrade mechanism.

### Milestone trajectory

M2.6 is skipped. Its responsibilities are redistributed without weakening the
product requirements:

- the append-only audit core already delivered by M2.3 remains authoritative;
- project logical deletion and the seven-day recovery skeleton move to M3.4,
  where the full project lifecycle is introduced;
- audit browsing and organization export remain in M9.4; and
- organization/user destructive lifecycle, asynchronous physical purge,
  retention convergence, and tombstones move to M9.6a.

Milestone 2R is a hard gate. No Milestone 3–10 implementation may begin or
merge until M2R passes. The implementation plan divides the work into boundary
enforcement, the coordinated Rust/schema migration, and independent parity
qualification.

## Alternatives rejected

### Keep application-callable routines but document them better

This leaves behavior split across languages and makes the later orchestration
milestones likely to add more procedures. Documentation does not restore Rust
type boundaries or one readable control flow.

### Ban every user-defined database function

Inlining every context parser and access predicate can make RLS policies
larger, duplicated, and more vulnerable to inconsistent edits. A tiny,
catalog-enforced RLS-only allowlist preserves reviewability without turning
PostgreSQL into the application layer.

### Remove RLS and rely on Rust authorization

This violates the specification's tenant-isolation defense in depth. Raw SQL
is confined to the adapter, but a missed tenant predicate must still fail
closed at the database boundary.

### Add a forward migration from schema 8

No deployed data needs preservation. Carrying both old and new routine shapes,
checksums, compatibility intervals, and transitional grants would add work and
permanent history without protecting a real user or environment.

### Defer the pivot until task orchestration

Milestones 4–8 add the most complex state transitions, leases, effects, and
fences. Deferral would increase the migration surface and encourage new code to
depend on the pattern being removed.

## Consequences

### Positive

- Developers and agents can follow business behavior through Rust types and
  application services.
- Domain decisions gain fast unit tests; persistence retains focused
  integration and concurrency tests.
- PostgreSQL remains authoritative and atomic without becoming a second
  application runtime.
- Static source checks and exact catalog checks prevent architectural drift.
- Later milestone plans inherit one clear rule before their complex workflows
  are implemented.

### Negative and residual risk

- M2R rewrites heavily tested migrations, adapters, compatibility checks, and
  database tests before feature development resumes.
- Some atomic SQL statements remain necessarily sophisticated. They must be
  named by a narrow Rust repository method and tested as persistence mechanics.
- RLS helpers still contain database security predicates and require specialist
  review, though application code cannot use them as services.
- All old local data is intentionally lost. A developer who does not reset will
  see checksum/readiness failure until the scoped reset is performed.
- Rust mistakes can still violate business policy within one tenant. Database
  constraints, RLS, transaction tests, and application tests remain mandatory.

## Requirement and verification links

| Requirement or invariant                    | Enforcement point                                      | Required test/evidence                                                                                                  |
| ------------------------------------------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| Rust owns business behavior                 | Domain/application boundaries and repository ports     | Unit tests for policy/transitions; source scan rejects production calls to user-defined routines                        |
| PostgreSQL remains authoritative and atomic | PostgreSQL adapter transactions and declarative schema | Multi-connection race/fault tests; constraint, lock, CAS, and rollback proof                                            |
| Tenant isolation remains defense in depth   | Forced RLS and typed transaction context               | Full role/context/cross-tenant matrix and pooled-context cleanup                                                        |
| Stored-routine boundary                     | Migration/readiness allowlist                          | Exact `pg_proc`/`pg_trigger` catalog assertions; RLS-helper body/owner/security/search-path/grant checks                |
| Behavior parity                             | M2R characterization and regression suites             | Sessions, OAuth, admission, final Owner, roles, idempotency, audit, and revocation tests unchanged at public boundaries |
| Pre-deployment rewrite is unmistakable      | Reset docs and compatibility checker                   | Clean migrations; rewritten internal upgrade tests; old checksum/schema rejection; local reset and Compose smoke        |

M2R implementation runs the narrowest affected tests plus `make fmt`,
`make lint`, `make test-unit`, `make test-integration`, `make compose-smoke`,
and `git diff --check`. Any public-contract input change additionally runs
`make generate` and `make generate-check`.

## Compatibility and rollback

There is deliberately no data or checksum compatibility with databases created
from the pre-M2R migrations. They are disposable and must be reset. Public HTTP
behavior, error codes, cookie/session semantics, authorization outcomes, and
audit meaning remain compatibility targets and require parity tests.

Before M2R acceptance, rollback means reverting the whole coordinated change
and recreating a disposable database from the matching migration set. Mixing a
binary and database from opposite sides of the rewrite is unsupported and must
fail readiness. After M2R acceptance, migrations 1–8 are immutable; rollback
uses a compatible binary or verified restore, and all schema corrections are
forward migrations.

## Approval

Linus Thorsell approved the Rust-owned business-logic boundary, RLS-only helper
exception, M2.6 redistribution, M2R gate, and one-time reset-required rewrite
of unreleased migrations 1–8 on 2026-09-08.
