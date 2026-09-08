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

Both layers are delete-only during M2R.2. Removing temporary debt or inlining an RLS candidate
requires regenerating the observations, while the fixed ADR maximum does not need to change.
Adding a helper, trigger, application caller, debt occurrence, built-in helper call, or broader
grant still fails even if the generated file is refreshed. Such an expansion requires an
owner-approved superseding ADR.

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
