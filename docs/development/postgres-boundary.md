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

The fixed policy remains delete-only throughout M2R. M2R.2 consumed every temporary-debt
definition, trigger, and Rust caller and regenerated only the observations; it did not edit or
refingerprint the authority. Adding a helper, trigger, application caller, debt occurrence,
built-in helper call, or broader grant still fails even if the generated file is refreshed. Such
an expansion requires an owner-approved superseding ADR.

The post-M2R.2 generated source state is 11 helper identities represented by 15 historical
definitions, zero removable definitions, zero triggers, zero Rust user-defined-routine calls, 37
historical policy-helper references, 30 final policies, seven policy removals, 22 routine
grant/revoke statements, and 17 exact catalog references. The maximum set did not become an
editable inventory: `postgres-boundary-policy.json` retains SHA-256
`2d66ef81a88232d615ede6d19a2853d70ccc38dd441d28e96b7cc89e19fdd6c2`.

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
  disposition.

## Commands

Run the enforced check with:

```sh
node tooling/checks/postgres-boundary.mjs
```

Inspect newly observed evidence without changing files:

```sh
node tooling/checks/postgres-boundary.mjs --observe
```

After an authorized delete-only M2R change, regenerate the evidence with:

```sh
node tooling/checks/postgres-boundary.mjs --write-observations
```

Always review the generated diff. Regeneration is not an escape hatch: the independent policy is
validated first and rejects any expansion. The enforced check is part of `make lint`, and its
adversarial fixtures run through `make test-unit`.
