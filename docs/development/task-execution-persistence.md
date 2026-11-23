# Task and execution persistence

M4.1 implements the storage contract of [ADR-0001](../adr/0001-execution-persistence.md)
under [ADR-0022](../adr/0022-workflow-persistence-foundation.md). It introduces
forward migration **15**, `00000000000015_task_execution_foundation.sql`, followed
by review correction **16**, `00000000000016_shared_provider_deliveries.sql`
under [ADR-0023](../adr/0023-shared-provider-delivery-identity.md). Migration 16
preserves all existing delivery IDs and timestamps. Migrations **1–15 and their
executable bindings remain unchanged** by the correction. Deploy with
`manager migrate` before starting schema-16 Managers. Rollback requires a
compatible binary, a forward correction, or a verified restore. Never repair
migration history or reset a database as an upgrade mechanism.

The Manager's Rust application and PostgreSQL adapter own the new contracts;
there is no new HTTP route, UI, provider effect, job runner, ingestion path or
worker endpoint. The [acceptance map](m4-1-plan.md) records qualification scope.

| Persistence class    | Relations                                         | Contract                                                                                                                                                                                            |
| -------------------- | ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Current task         | `tasks`                                           | Direct organization/project ownership, lifetime-unique Plane connection/work-item identity, immutable settings reference, separate lifecycle and scheduling, positive revision and UTC observations |
| Operational timeline | `task_events`                                     | Append-only attribution, prior/current lifecycle, scheduling, revision, reason, command/delivery references, correlation and database time                                                          |
| Provider identity    | `provider_delivery_identities`, `task_deliveries` | One private connection identity plus isolated project references; exact provider/event/version/digest binding, receipt time and no raw body                                                         |
| Accepted command     | `task_commands`                                   | Immutable source identity/version, typed origin/kind, actor, accepted authority generation/basis, expected task revision, instruction/head binding and request fingerprint                          |
| Immutable inputs     | `execution_snapshots`, `execution_snapshot_items` | Exact task/settings ownership, ordered bounded copied source, identity/version and independently checked SHA-256; no new artifact storage                                                           |
| Attempt definition   | `executions`                                      | Insert-once attempt number/type, initiating origin/command, snapshot/settings references, requested runtime, pinned retention and creation time                                                     |
| Lifecycle facts      | `execution_events`, `execution_stage_results`     | Ordered execution/task revisions, fences, assignments and typed observations; no observation creates verification authority                                                                         |
| Assignment history   | `execution_assignments`                           | Append-only monotonic reservation/revocation epochs and fences; no worker authentication or execution capability                                                                                    |
| Runtime projection   | `execution_runtime`                               | Only current phase/revision/fence/assignment/deadline/timestamps; a partial unique index permits one nonterminal execution per task                                                                 |
| Terminal result      | `execution_results`                               | Exactly one insert-once outcome per terminal execution; typed event binding, sealed summary and pinned retention deadline                                                                           |
| Corrections          | `execution_corrections`                           | Append-only target-bound, numbered predecessor chain, actor, reason, replacement annotation and database time; no original fact is rewritten                                                        |

Every project-owned child has direct organization and project columns plus scoped
foreign keys. The private connection ledger carries organization and constrained
connection ownership, independently of any project's routing reference.
A matching UUID from another tenant, project, task, snapshot,
execution or correction target cannot substitute for its real parent.
Internal IDs are UUIDv7 and lifecycle timestamps are `timestamptz`.

## Transactions and authorization

Every ordinary operation accepts an existing capability-specific grant. The
adapter rechecks the active actor, active organization, membership lifecycle and
current project role, locks the organization and project before task/runtime
rows, then applies the application-owned storage checks. Revoked grants confer
no stored authority. Role changes and project remapping use the same aggregate
serialization boundaries. The project remap interlock now queries real
nonterminal tasks under that project lock; awaiting feedback/review remain
nonterminal even though their execution has ended.

Viewer status reads use a distinct column-minimal projection and do not select
snapshots, commands, stage output or result summaries. Forced RLS independently
restricts those source-bearing relations to Developer-or-higher current access.
The settings head exposes only safe relational pin metadata to workflow readers;
the source-containing settings revisions keep their configuration permissions.
A lock-only Developer policy has `WITH CHECK (false)` and permits no project
configuration mutation. Platform reads use a separate organization-scoped port,
require a reason, and commit an attributed audit row including the task UUID as safe `after_state.record_id` before returning. A global
administrative context cannot select a workflow tenant implicitly.

Concrete storage transactions are:

- Task creation: validate current selected identity/settings, insert the lifetime
  identity and initial event together, append a safe audit, and commit. Equal
  duplicate identities return the original projection; conflicting attribution
  or references cannot create a replacement task. Current prerequisites keep new
  records explicitly paused; M4.2 owns actual trigger eligibility.
- Delivery recording: validate the selected connection scope, insert immutable
  metadata or return an identical existing record. A changed digest/event/version
  under the same connection/delivery key conflicts. The insert-only
  `provider_delivery_identities` ledger deduplicates at connection scope;
  `task_deliveries` holds distinct project references. A composite metadata FK
  binds each reference to the same identity. Runtime has no ledger SELECT,
  UPDATE or DELETE privilege. Routing to another authorized project does not
  expose the first project's records. Ledger insertion and the reference commit
  together; no shared identity lookup bypasses project RLS.
- Command recording: lock the task, check immutable source replay, record current
  actor/authority and typed input, append its task event/revision and audit in one
  transaction. Replays preserve the original meaning; conflicting source reuse
  fails. Provider source keys span tasks; UI source keys remain project-scoped. Unknown
  provider versions stay null and use the immutable delivery as their identity
  boundary; no synthetic ordering/version is invented.
  The Manager computes SHA-256 over `linex-command-fingerprint-v1` canonical
  length-tagged fields covering scope, actor, task, origin/kind, source/version,
  provider actor, delivery, revision, instruction, head SHA and caller-normalized
  source digest. A fresh internal record ID preserves replay identity. The caller
  cannot omit an effect or attribution input from the stored fingerprint.
- Execution creation: check the task revision, allocate a new attempt number,
  insert snapshot/items/definition, initial fact and runtime, advance the task
  event/revision, append audit and commit. The partial unique index independently
  forbids a second live attempt. Retrying/restarting never edits an old attempt.
- Execution append: lock task/runtime, check expected task/runtime revisions,
  fence and assignment identity, append assignment/stage/terminal facts, CAS the
  runtime, append the task event/revision and audit, and commit. Terminal writes
  advance the fence before commit and reject every later authoritative append.
- Correction: serialize on the task, verify the latest target-bound predecessor,
  append a reasoned next record and audit. Ordered foreign keys prevent cycles,
  cross-target chains and branching. Corrections are historical annotations;
  state corrections remain explicit M4.3 decisions.

All operations are short database transactions. None spans provider I/O. A late
constraint or audit failure rolls back every row and revision in that operation.
Deferred aggregate foreign keys prevent committing a definition without runtime,
a current projection without its event, or a terminal projection without its
unique matching result. SQL provides persistence and declarative integrity;
Rust owns validation, pin decisions and stale/terminal rejection.

## Reconstruction

`reconstruct_execution` loads the insert-once creation time and ordered facts,
checks contiguous revisions and nondecreasing database observations, replays
phase/assignment/stage/terminal storage changes, checks monotonic assignment
identity/fences, rejects unused or missing assignment facts, and compares the
result with the persisted projection. Stage observations must belong to stage
facts, and terminal outcome/event/timestamps/reason must agree. Missing terminal
results, stale or contradictory runtime fields, gaps, late facts and unknown
vocabulary fail closed. The operation reports inconsistency; it does not invent
success, rewrite history or repair state automatically.

An initial readiness attempt may continue into implementation and validation in
that same definition. The attempt type records why it began. Ordinary later
attempts retain the prior exact settings pin; restart binds the current numbered
head and creates a new definition/snapshot. Retention is captured from the exact
immutable settings through a composite foreign key and is never resolved from
new defaults at terminal time. Full task transition/completion guards remain
M4.3/M7; storage success alone never starts a worker or publishes work.

## Bounds and later consumers

Snapshot storage admits 1–1,000 items, at most 256 KiB per copied item and 4 MiB
of copied text per snapshot. Source identity/version are bounded; hashes are
checked before insertion. These are storage bounds, not M7.1's complete snapshot
builder or attachment limits. Stage summaries are at most 32 KiB, terminal
summaries 64 KiB, and correction annotations 32 KiB. Ownership, authorization,
state, revisions, fencing and relationships are relational rather than JSON.
The audit payload contains safe internal record IDs only.

Snapshot membership is sealed once referenced by a definition. Runtime has
SELECT/INSERT only on immutable project tables; the connection ledger has INSERT
only. Runtime has no DELETE on any workflow table.
Physical purge remains the scoped, audited M9.6a operation; this package grants
no general delete permission as a retention shortcut.

| Owning package | Boundary                                                                                                                                                                                          |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M4.2           | [Verified durable ingestion](plane-delivery-ingestion.md), normalized provider events, seven-day raw retention, trigger eligibility, and durable acknowledgement. Setup receipts remain separate. |
| M4.3           | Enumerated task transitions, independently verified guards, actual commands/retry/restart/cancel policy, lifecycle barrier consumption and atomic scheduling intents                              |
| M4.4–M4.5      | Operational jobs/leases, worker assignment consumers, outboxes, delivery and reconciliation; no operational lease or provider effect exists here                                                  |
| M4.6–M4.7      | Task routes/UI/SSE and the real-path walking skeleton; `make test-walking-skeleton` remains deferred                                                                                              |
| M5             | Real credential versions and verified secret grants. `credential_version_id` must remain null until a forward migration adds real constrained ownership and availability.                         |
| M6             | Worker/server/boot identity and execution capabilities. M4.1 reservation epochs have null worker/server/generation fields and grant no tenant data access.                                        |
| M7             | Complete authoritative input/result builders, independent validation and real artifact references. Snapshot artifact IDs are constrained unavailable; no blob or validator is invented.           |
| M9.6a          | Scoped destructive purge after retention/deletion obligations, without rewriting immutable history                                                                                                |

Codex health, authoritative machine availability, and secret verification
remain scheduling blockers. Plane ingestion is available on deployments that
configure its private object storage and Manager processor.

## Verification

`postgres_m4_1_contract` uses real authorization and runtime-role repository paths
with independent pools. Its synthetic provider discovery rows and retained scale
fixture are test-only. The suite covers concurrent identities/attempts/terminal
writes, revision/fence rejection, rollback, history/corrections, real project
guards, role revocation, Viewer isolation and unforced plans over 10,000 tasks
and related execution/history rows. Domain/application tests cover replay and
structural input/pin boundaries. Existing clean/every-prefix migration,
readiness/catalog, RLS/helper, frozen-binding and Compose checks cover schema 16.
Actual gate results belong in the M4.1 implementation record.

Review regression coverage in `workflow/delivery_tests.rs` includes existing-data
upgrade, concurrent multi-project routing, shared-key metadata conflicts,
project-reference misuse, private ledger privileges and revoked access.
`developer_viewer_revocation` checks that two administrative reads in the same
project retain different task IDs in safe audit metadata, along with exact actor,
organization/project, reason, correlation and UTC timestamp. Existing audit-fault
coverage still requires the read audit to commit before returning status.

The completed migration freeze includes version 16 and its executable binding.
Every subsequent SQL correction requires migration 17 or later.

The M4.3 [task transition contract](task-transitions.md) builds on these storage
classes. It uses forward migration 18 for transition intents and verified PR
observations. Migrations 1–17 remain frozen.

M4.4 adds [durable task jobs](task-jobs.md) and forward migration 19. A job lease
and its fence govern delivery. Execution revisions, assignment epochs, and the
immutable execution definition retain their separate authority.
