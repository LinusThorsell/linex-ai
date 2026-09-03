# ADR-0001: Immutable execution definition with fenced runtime projection

- Status: Accepted
- Date: 2026-09-03
- Deciders: Linus Thorsell
- Spec references: Sections 5.2–5.3, 6.7, 11, 16–18
- Work packages: M4.1, M4.3–M4.4, M7.1, M7.6

## Context

The specification defines an Execution as an immutable attempt, but the conceptual Execution also contains information that cannot exist when the attempt is created: assignment, start/end times, resolved runtime, state, outcome, Git SHAs, validation, Codex result, and artifact references.

Treating all of this as a freely mutable row would make historical meaning easy to overwrite and would weaken stale-worker fencing. Delaying creation until completion would leave scheduling and worker commands without a durable execution identity. Full event sourcing is explicitly outside v1 scope.

The persistence contract must therefore distinguish immutable attempt intent and historical facts from the mutable projection needed for efficient scheduling and UI queries.

## Decision drivers

- Preserve exact inputs, configuration, results, and attribution for every attempt.
- Reject late results from canceled, replaced, or lost workers.
- Support atomic task transitions, jobs, outbox intents, and execution updates.
- Keep current-state queries simple without making a mutable projection the only history.
- Permit explicit retention purge without permitting in-place semantic correction.
- Avoid a general event-sourced architecture in v1.

## Considered options

### Option A — One mutable execution row plus audit events

Store all creation and lifecycle fields together and update them over time. This is simple to query, but “immutable” would become convention only, accidental updates could rewrite the inputs or result, and audit records could disagree with the row.

### Option B — Fully event-source executions

Store only events and derive all current execution state. This gives strong history but introduces event-versioning, replay, projection-rebuild, and operational complexity that v1 does not require.

### Option C — Immutable definition and facts with a fenced mutable projection

Insert the attempt definition once, append lifecycle facts and a final result, and update a small current-state projection through the authoritative transition service. This preserves history while keeping operational queries straightforward.

## Decision

Select Option C.

An Execution is a logical aggregate composed of deliberately different persistence classes:

1. `executions` is the immutable attempt definition. It contains only facts known at creation: organization, project, task, attempt number and type, command/origin, immutable input-snapshot reference, settings revision, requested CLI/model/reasoning values, credential-version reference, and creation time. Runtime application code may insert and read these rows but must not update them. Attempt type records why the execution began, not an exclusive list of phases it may traverse: an initial `readiness` execution may continue through implementation on the same worker after the verified ready gate; if it ends for feedback, the authorized continuation creates a new `implementation` execution.
2. Input snapshots and their item references are immutable. Provider content is copied or referenced with recorded provider version/identity and content hash as appropriate. Later provider edits affect only a later execution snapshot.
3. `execution_events` and typed stage-result records are append-only. They record lifecycle facts and intermediate readiness/implementation/validation observations with event identity, execution/task revisions, actor/origin, reason, correlated job/delivery/command, fence, and Manager-observed UTC time. An intermediate result never authorizes a transition by itself; the deterministic transition guard records its own evaluation.
4. `execution_assignments` records each assignment epoch, worker/server/boot generation, organization affinity, and fencing identity. Replacement or revocation appends a fact and advances authoritative fencing; an old epoch is never reused.
5. `execution_runtime` is a mutable query/coordination projection containing current phase, current assignment epoch, revision, deadlines, and non-authoritative convenience timestamps. It may be changed only by typed transition functions using compare-and-swap revision and the current fence. It is reconstructable from immutable definition/facts and is not sufficient audit evidence by itself.
6. `execution_results` is inserted once when an execution reaches a terminal outcome. It contains final outcome/reason, start/end observations, resolved runtime, SHAs, script/validation records, sealed structured Codex result, and immutable references to artifact records. Exactly one authoritative result is allowed per execution.
7. A factual correction is a new correction/supersession row identifying its predecessor, author, reason, and time. It does not update the original definition, event, assignment, or result.
8. Artifact retention and deletion update artifact/tombstone records. They do not rewrite the execution result to pretend an artifact never existed.

A transition transaction locks the task and runtime projection, validates expected revisions and the current assignment/fencing epoch, appends the event and any terminal result, updates current projections, and inserts any job/outbox intent atomically. Failure rolls the whole transition back. A terminal or fenced execution rejects later worker results and uploads.

Database privileges, constraints, and migration tests must make immutable/history tables non-updatable by normal runtime repositories. The explicitly authorized retention/purge path may delete records when the specification requires physical deletion, but it may not edit their historical meaning first.

API DTOs may present these records as one Execution resource. They must not imply that every field lived in one SQL row or expose internal fencing material.

## Consequences

### Positive

- Inputs and finalized results cannot be silently rewritten.
- Current queries remain efficient and do not require general event replay.
- Crash recovery can compare the projection with append-only facts.
- Stale assignment epochs and worker results have an explicit rejection boundary.
- Corrections and retention remain explainable.

### Negative and residual risk

- More tables and transactional invariants are required than in a single-row design.
- Projection repair tooling must be deterministic and restricted.
- A database operator remains able to alter data and is inside the trusted operational boundary.

### Follow-up

- M4.1 defines exact SQL names, constraints, privileges, and clean/upgrade migrations.
- M4.3 defines the transition table and transaction contract.
- M4.4 defines assignment epochs and fencing behavior.
- M7.1 and M7.6 define snapshot and terminal-result schemas.
- Document a restricted deterministic projection-rebuild/check command before production qualification.

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| DATA-06: atomic transition and immutable history | Transition repository and PostgreSQL transaction | Fault injection proves task/event/job/outbox/projection commit or roll back together |
| TASK-02: stale work cannot regress task state | Runtime revision and assignment fence | Late result/upload from every replaced or canceled epoch is rejected |
| TASK-03: exact attempt reconstruction | Definition, snapshots, events, assignments, result | Reconstruct every attempt and compare with API projection |
| Spec §6.7 correction rule | Correction/supersession records | Runtime update denial and correction-chain tests |
| Spec §8.5/§16 deletion | Authorized mark-and-sweep path | Purge deletes only due scoped records while retaining required tombstones |

## Compatibility and rollback

This decision is a pre-schema contract. Initial migrations should create the separated tables directly. Later changes to immutable column meaning, event/result semantics, or assignment fencing require a new ADR and forward migration. A release rollback may use an older binary only when its declared schema compatibility includes the current schema; destructive rollback uses the documented database restore procedure.

## Approval

This is a technical interpretation that preserves externally observable behavior and strengthens existing immutability and fencing requirements. The product owner approved it on 2026-09-03.
