# Task transitions and commands

Task lifecycle is Rust-owned. PostgreSQL records the current projection, the
event that explains it, immutable attempt facts, and the work issued by that
event. Scheduling status and its typed pause reason are separate fields.
A command acts on the existing Plane-created task. Commands that start work
commit an attempt preparation intent. Claim creates the new execution after
the authoritative inputs for its immutable snapshot are available. The browser
Start action and bare `/linex` both use `Continue`.

## Command table

| Command           | Source lifecycle                                                                                                                        | Gate                                                                       | Result                                                                                                    |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Continue          | Queued                                                                                                                                  | Current project and Plane eligibility, existing task revision              | Queue readiness preparation on the task's creation pin                                                    |
| Continue or steer | Awaiting feedback or review                                                                                                             | Current eligibility for continuation, including scope and current revision | Queue implementation after readiness feedback or a revision on the retained lineage                       |
| Cancel            | Queued, provisioning, assessing, implementing, validating, awaiting feedback, awaiting review, revision queued, merge queued or merging | Current cancel authority and task revision                                 | Fence any live attempt, retain work, clear transient labels, and request cleanup when an execution exists |
| Retry             | Canceled or failed                                                                                                                      | Current eligibility and verified retained ancestry when a branch exists    | Queue a new execution on the retained settings and lineage                                                |
| Restart           | Canceled or failed                                                                                                                      | Current eligibility and enabled settings head                              | Queue a new execution with a fresh lineage and retain the superseded lineage                              |
| Merge             | Awaiting review                                                                                                                         | Current merge authority and command head equal to the bound PR head        | Queue an independent merge check                                                                          |

Illegal or stale commands conflict. The repository rechecks the current role
under the authorization lock before checking the immutable command identity.
A delayed claim reloads the recorded command actor and the exact capability
before creating an execution. The Plane trigger can also authorize an initial
claim. Scoped platform commands and their delayed effects require a current
administrative grant and audit reason.
An exact replay returns the original command ID and event revision. Changed
inputs under an accepted identity conflict. Merge reauthorization reloads the
recorded actor and checks the immutable command and task revision again before
issuing merge intent. Revocation records `forbidden` and returns to review.

## Verified transitions

| Prior state                            | Required facts                                                                                             | Next state and durable effects                                                                |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Queued or revision queued              | Eligible scheduling, fresh scoped work-item read, enabled project, due preparation and immutable input pin | Provisioning. Insert attempt and schedule provision and Plane running effects                 |
| Provisioning                           | Current assignment, independently verified worker-generation self-check and checkout                       | Assessing for readiness work, implementing for a later attempt with readiness already settled |
| Assessing                              | Ready plan and verified clean checkout                                                                     | Implementing on the same execution                                                            |
| Assessing                              | Durable clarification                                                                                      | Awaiting feedback. Fence the finished execution, request cleanup and Plane feedback           |
| Implementing                           | Agent process exit and immutable result/filesystem snapshot                                                | Validating. Schedule trusted verification and publication                                     |
| Validating                             | Trusted checks or publication pending                                                                      | Remain validating                                                                             |
| Validating                             | Deterministic checks passed and independently confirmed expected GitHub head and ready PR                  | Awaiting review. Record PR identity and finish and fence execution                            |
| Validating                             | Durable feedback, with any draft independently verified                                                    | Awaiting feedback. Finish and fence execution                                                 |
| Merge queued                           | Current authority, exact bound head, current eligible human approval and satisfied requirements            | Merging. Issue merge intent                                                                   |
| Merge queued or merging                | Changed head or lost command authority                                                                     | Awaiting review. The prior effect revision is stale                                           |
| Merge queued or merging                | Verified conflict                                                                                          | Revision queued. Prepare conflict repair                                                      |
| Current lineage with verified bound PR | GitHub independently confirms merge                                                                        | Completed. Schedule Plane synchronization                                                     |
| Current lineage with verified bound PR | GitHub independently confirms unmerged close                                                               | Canceled, with cleanup when active                                                            |
| Canceling                              | Cleanup completion for the cancellation's intent                                                           | Canceled                                                                                      |
| Active execution                       | Classified infrastructure or Codex failure with retry budget and enabled project                           | Fence the old attempt and queue new preparation with backoff                                  |
| Active execution                       | Validation failure or agent blocker                                                                        | Awaiting feedback, with cleanup                                                               |
| Current noncompleted task              | Contradictory internal lifecycle/execution facts                                                           | Failed. Fence further effects and record a safe diagnostic                                    |

Completed tasks never reopen. Feedback and review have no live execution.
Provider observation identity, arrival order, worker reports, and agent output
do not replace fresh verification. Stale observations cannot advance a task.
Retry budgets are two infrastructure retries and one Codex process/provider
retry. Validation failures, agent blockers and cancellation have zero
automatic retries under this policy.

## Plane and project lifecycle

An independent work-item read can cancel queued work after trigger removal or
a human assignment. After work starts, assignment alone leaves it running.
Trigger removal or Plane Done before merge stops automation, preserves any
retained branch or PR, and records the reason. An edit never rewrites a
snapshot. A disabled project can still read recent changes for an existing
active task using a previously verified label identity bound to the current
settings and Plane connection. Task creation continues to require current readiness. Plane delivery admission and lifetime uniqueness retain their M4.2
contracts. See [Plane delivery ingestion](plane-delivery-ingestion.md).

Project disable applies its queued cancellation barrier under the project lock
and allows active work to continue. Deletion records the all-work barrier and
fences the affected executions before ordinary visibility ends. Organization
suspension pauses queued work and fences active work before tenant denial.
Cleanup is durable even when ordinary access ends.

## Persistence and package boundaries

Migration 18 adds forced-RLS transition intents and append-only PR observations.
Accepted command, projection, event, attempt facts, audit and intents commit
together. The intent key includes tenant, project, task, event revision and
kind. Each intent refers to an issued transition. The expected revision and
execution fence remain mandatory when a later consumer executes an intent.

The [durable task job contract](task-jobs.md) binds internal intents to schema-19
jobs in the same transaction and applies verified results under a current lease.
The [provider outbox contract](provider-outbox.md) binds provider intents to
schema-20 effects in the issuing transaction. M4.6 owns task APIs and streams,
and M4.7 owns the walking skeleton. Provider command parsing, identity resolution, real worker proofs and
GitHub effects are owned by the later collaboration and execution packages.
Codex, machine and secret readiness retain their existing project blockers.
