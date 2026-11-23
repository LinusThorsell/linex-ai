# PostgreSQL routine and trigger boundary

The boundary has two deliberately separate machine-readable layers:

- `tooling/policies/postgres-boundary-policy.json` is the compact authority derived from
  ADR-0016. It fixes the maximum RLS-helper identities and contracts, temporary routine and
  trigger identities/definitions, approved helper call graph and built-ins, grants, and exact
  Rust debt occurrences. The checker pins its canonical fingerprint, so an observation or
  equal-count policy edit cannot expand it silently.
- `tooling/policies/postgres-boundary-observations.json` is generated evidence. It records the
  exact current routine definitions, triggers, grants, policy references, Rust SQLx callers, and
  compatibility/integration catalog references. It detects an incomplete or stale inventory but
  does not authorize additions.

The fixed policy remains the immutable delete-only M2R.1 record. M2R.2 consumed every
temporary-debt definition, trigger, and Rust caller and regenerated only the observations; it did
not edit or refingerprint the authority. M2R.3 adds an independent final-state invariant directly
to the checker: exactly the 11 approved helper identities/15 historical definitions must remain,
the latest definitions must be ten invokers plus the sole
`context_user_is_active()/function` definer, and both triggers and production/test Rust SQLx
routine calls must be empty. Therefore refreshing observations cannot reauthorize even an exact
former debt definition, trigger, legacy call, direct helper call, or a new helper. Any expansion
requires an owner-approved superseding ADR.

The final generated source state is 11 helper identities represented by 15 historical
definitions, zero removable definitions, zero triggers, zero Rust user-defined-routine calls, 37
historical policy-helper references, 30 final policies, seven policy removals, 22 routine
grant/revoke statements, and 17 exact catalog references. The maximum set did not become an
editable inventory: `postgres-boundary-policy.json` retains raw-file SHA-256
`2d66ef81a88232d615ede6d19a2853d70ccc38dd441d28e96b7cc89e19fdd6c2`, while the checker's
format-independent canonical JSON anchor remains
`89005b2f899819d0865cfb67d68dffb0f1d5a2d8d6767ae0a3fd9a659bfcc89c`.

All remaining routines are side-effect-free and policy-only. Ten are `SECURITY INVOKER`.
`context_user_is_active()` is the sole `SECURITY DEFINER` helper because querying the context
user through ordinary forced RLS while membership policies are being evaluated would recurse. It
accepts no caller ID, returns one boolean, has a fixed `pg_catalog` search path and migration
owner, and is executable only by runtime. Readiness verifies the canonical definition of every
helper and production code never calls one directly.

## What is checked

Routine identity is schema, name, kind, and normalized input argument types. Quoted and unquoted
PostgreSQL identifiers are tokenized and normalized according to PostgreSQL case rules. Every
routine body must be extractable; dollar-quoted, SQL `RETURN`, atomic, single-quoted, and escape
string bodies are supported, including newline-concatenated literals and Unicode escapes.

The checker:

- rejects non-allowlisted routines and triggers, including quoted ordinary, constraint, and event
  trigger names;
- rejects dynamic SQL in procedural migration blocks and stored routines;
- fails closed on routine/policy `ALTER`, routine/trigger `DROP`, default routine privileges, and
  schema-wide routine grants;
- models quoted and multi-routine `GRANT`/`REVOKE` statements and the resulting EXECUTE ACL;
- fixes each RLS helper's return type and permits only its reviewed helper and read-only
  `pg_catalog` calls;
- rejects helper DML, catalog DDL, row locks, signaling/session effects, exception raising, and
  every exception handler without a documented policy exception;
- permits RLS-helper calls only in policies and explicitly pinned temporary routine-to-routine
  debt;
- inspects only expressions passed to SQLx, statically resolving literals, constants, `concat!`,
  `include_str!`, and SQLx query files, while rejecting unresolved production SQL;
- recursively scans `.rs` files plus every source pulled in through `include!` or `#[path]`, even
  when the included file has a non-`.rs` suffix; and
- snapshots exact routine references in the Rust compatibility checker and JavaScript integration
  catalog tests; and
- labels every observed routine definition, trigger, and Rust call site with exactly one M2R
  disposition; and
- applies the fixed post-M2R state after the historical maximum-policy check, so observation
  regeneration cannot restore any consumed debt.

## Commands

Run the enforced check with:

```sh
node tooling/checks/postgres-boundary.mjs
```

Inspect newly observed evidence without changing files:

```sh
node tooling/checks/postgres-boundary.mjs --observe
```

After an authorized forward change affects the observed catalog evidence, regenerate it with:

```sh
node tooling/checks/postgres-boundary.mjs --write-observations
```

Always review the generated diff. Regeneration is not an escape hatch: the historical policy and
fixed final-state invariant are validated first and reject expansion. The enforced check is part
of `make lint`, and its adversarial fixtures run through `make test-unit`.

Migrations 1–8 have a separate raw-byte SHA-384 freeze:

```sh
node tooling/checks/migration-freeze.mjs
```

That manifest fixes every filename, regular-file type, byte, and exact
filename-to-version-to-embedded-Rust-source mapping. Mutation, removal, rename,
symlink or duplicate entries, malformed aliases occupying a frozen version,
version substitution, and swapped/alternate/inline executable bindings fail
with the instruction to add migration 9 or later; an actual version-9 file is
accepted. This check also runs in `make lint` and has filesystem and source
binding regressions in `make test-unit`.

## Downstream Rust/SQL review checklist

For every database-backed package after M2R:

- keep decisions, validation, authorization, lifecycle, idempotency, cleanup eligibility, and
  orchestration in typed Rust application/domain code;
- keep adapter SQL parameterized and limited to reads, transactions, explicit row/advisory locks,
  PostgreSQL-observed time, compare-and-swap writes, bounded cleanup, and mechanical DML;
- preserve the documented global lock order and add forced-overlap tests for a new competing path;
- never call an RLS helper or other user-defined routine from production or test SQLx, and never
  add a business routine or ordinary/constraint/event trigger;
- add a new side-effect-free RLS helper only after an owner-approved superseding ADR, with exact
  body/search-path/security/EXECUTE/readiness/adversarial coverage;
- add schema changes only as forward migration 9 or later; never edit, rename, remove, or replace
  migrations 1–8 or repair `_sqlx_migrations`;
- keep runtime grants minimal, force RLS on every product table, retain explicit organization
  context plus server-side RBAC, and add negative cross-tenant/direct-DML tests; and
- update compatibility catalogs, generated observations, traceability, threat evidence, clean and
  prefix-upgrade coverage, and representative plans together with the implementation.

## M4.1 additive schema

Migrations 15–16 add the [workflow foundation](task-execution-persistence.md) without
changing the eleven ADR-0016 helpers or adding any routine/trigger/caller. Exact
schema-16 readiness covers 63 forced-RLS product tables and 131 policies.
The shared connection identity ledger permits runtime INSERT only; project
references retain their original read boundary. Migrations 1–16 and their embedded
bindings are frozen. Generated observations record the new policies; the fixed
helper authority is unchanged.

Migration 17 adds forced RLS to the two Plane ingestion tables. The
dispatch context sees queue routing only. Callback admission and scoped Manager
leases use separate policies for the delivery content and exact current
credential. Schema-17 readiness checks 65 forced-RLS tables and 160 policies.
The eleven policy-only helpers and the frozen 1–16 bindings are unchanged.
