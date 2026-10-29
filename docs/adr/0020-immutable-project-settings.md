# ADR-0020: Immutable project settings and pinned resolution

- Status: Implementation decision within the approved v1 specification
- Date: 2026-10-28
- Spec references: §§4–6, 8.2–8.4, 11–16, 18, 20, 25, 33
- Work package: M3.5

## Context and decision

Extend the existing project aggregate with immutable settings revisions and one
relational head. A revision has a UUIDv7 identity, project-scoped number, author,
PostgreSQL-observed UTC time, normalized requested values, immutable default
inputs and resolved effective values. Provider mappings remain owned by M3.4;
each revision captures their exact selection and aggregate revision. Historical
reads never consult today's mappings or defaults. JSON carries typed configuration
values only; ownership, head identity, sequence, attribution and grant generation
remain relational. Runtime cannot update or delete history. Future M4 references
must use the organization/project/revision composite key and retain it until all
reference/retention obligations finish. Purge is not implemented here.

Both settings and mapping edits acquire the existing actor/organization/project
locks. Settings compare the project aggregate revision as well as their numbered
head; this prevents stale editors from bypassing remapping and lifecycle guards.
A changed mapping appends a newly resolved settings snapshot in the same edit
transaction once a settings head exists; name-only changes retain that head. No
settings write creates provider effects or asserts external readiness. An append,
head advancement, aggregate revision and safe metadata-only audit commit together.

Defaults are explicit `inherit` or `override`. Settings writes are complete typed
replacement documents. The initial read supplies explicit inheritance and nullable
optional values; submitted documents must include every field, even nullable
fields. Omission is rejected. Null is rejected for inheritable settings. Optional
model/effort, scripts, machine and state selections have explicit empty semantics.
Instructions and script bytes are preserved except CRLF normalization; strings
used as identifiers are trimmed and bounded. Deliberate empty overrides are not
silently converted into inheritance. Partial document mutation is not supported;
the HTTP PATCH operation replaces the complete settings document atomically.

Bash validation uses a narrow application port implemented by a trusted bounded
`bash --noprofile --norc -n` subprocess with a cleared environment and stdin.
No submitted code is evaluated. Input/output/time/concurrency are bounded and
source-bearing diagnostics are discarded. Execution is a later package.

Current/history configuration reads and writes require current Owner/Operator
configuration authority. Scoped administration remains separate, reasoned and
audited. Viewer operational projections do not gain settings. Numeric revisions,
strong ETags, required If-Match and bounded history use existing conventions.
The generated client remains derived from explicit Rust transport DTOs.
Validation failures may return the static `X-Linex-Validation-Field` response
header, exposed by CORS, while preserving the exact stable error envelope.

The application pin policy returns an exact immutable resolved revision from
transaction-loaded facts after enabled/readiness and scope checks. Retained retry
pins preserve that revision; restart selects the latest eligible head. M4 must
load those facts and recheck current authority under the existing actor/organization
locks, then the project lock, before acquiring task locks in the same transaction.
It must persist the reference before
releasing the locks. A pin is not authorization. There is no task persistence,
task endpoint or orchestration in this package.

The product owner approved deployment-configured script timeout bounds, initially
1–7,200 seconds, on 2026-10-29. They are trusted resolution inputs captured with
each revision; M9.5 owns the later revisioned platform settings interface.

Secret configuration stores only immutable reference IDs, environment names and
stage selections, plus the project grant generation. M5 supplies current verified
grant/version authority under the project lock. An unverified reference never
satisfies readiness, and restoring a project never revives its revoked grants.

## Alternatives and consequences

Resolving history against current defaults would rewrite its meaning. Separate
mutable mapping sources inside settings would bypass M3.4 guards. A generic JSON
patch would make omission/null/override semantics ambiguous. Database routines or
business triggers would violate ADR-0016. Complete snapshots cost storage but keep
resolution deterministic and future execution references small.

Forward migration 13 extends schema 12. Migrations 1–12 remain byte-identical;
the completed baseline through 13 is frozen and later SQL changes require 14 or
higher. The ADR-0016 helper allowlist is unchanged. Deployment migrates before rolling out;
rollback requires a compatible binary, a forward fix or verified restore.

## Verification

Domain normalization/resolution/boundaries, Bash non-execution attacks, real
runtime-role races/rollback/history denial/retention/isolation, pin/retry/restart,
HTTP conditions and generated contract, browser save/history/conflicts/keyboard/
axe/context switching, exact catalogs and all required package gates must pass
before completion. The implementation record records actual evidence.
