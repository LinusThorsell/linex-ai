# Task reads, commands and streams

The task API is delivered under M4.6. The public contract comes from the
Manager handlers and DTOs. The generated Fetch SDK includes the task
operations and SSE methods.

## Routes and projections

Ordinary paths start at `/api/v1/organizations/{organization_id}/tasks`.
All requests use the browser session contract. The task identifier resolves to
one project within the selected organization. An invalid or inaccessible
identifier returns `404 not_found`. A member without a project assignment
cannot read that project's records. The organization list returns the records
that the current membership and project assignments permit.

| Suffix and method                               | Required authority                                 | Response                                                                       |
| ----------------------------------------------- | -------------------------------------------------- | ------------------------------------------------------------------------------ |
| Collection GET                                  | Active member with access to each returned project | Operational task page                                                          |
| `/{task_id}` GET                                | Viewer or higher                                   | Operational task and revision ETag                                             |
| `/{task_id}/details` GET                        | Developer or higher                                | Operational fields, Plane author, settings revision and 25 execution summaries |
| `/{task_id}/events` GET                         | Viewer or higher                                   | Operational timeline page                                                      |
| `/{task_id}/details/events` GET                 | Developer or higher                                | Operational timeline plus actor and command identity                           |
| `/{task_id}/stream` GET                         | Viewer or higher                                   | Operational snapshot and events                                                |
| `/{task_id}/details/stream` GET                 | Developer or higher                                | Operational snapshot and developer events                                      |
| `/{task_id}/commands/cancel` POST               | CancelTask capability                              | Durable acceptance receipt                                                     |
| `/{task_id}/commands/merge` POST                | RequestMerge capability                            | Durable head-bound acceptance receipt                                          |
| `/{task_id}/commands/start` or `/continue` POST | StartTask capability                               | Durable continuation receipt                                                   |
| `/{task_id}/commands/steer` POST                | SteerTask capability                               | Durable steering receipt                                                       |
| `/{task_id}/commands/retry` POST                | RetryTask capability                               | Durable retry receipt                                                          |
| `/{task_id}/commands/restart` POST              | RestartTask capability                             | Durable restart receipt                                                        |
| `/{task_id}/operations/{operation_id}` GET      | Developer or higher                                | Scoped browser command progress                                                |

Owners have implicit project access. Operators inherit Developer access.
A separate `/api/v1/admin/organizations/{organization_id}/tasks` subtree
provides collection, detail, timeline, command, operation and stream routes. It requires a current
allowlisted GitHub numeric identity and `X-Linex-Admin-Reason`. The
collection is operational and individual task responses use the Developer
projection. The audit row for the exact organization, collection or task
scope commits before a response starts. An operation read records both the
task ID and the exact operation ID in that audit row.

The operational task includes project and task IDs, Plane work-item ID and
available title and priority, lifecycle, scheduling status and pause
reason or reset time, revision, and UTC creation and update times. The ID is an
external work-item reference without routing or secret material. Execution
summaries select only attempt number and type, phase, settings revision ID
and creation, start and end times. The operational timeline uses revision,
event ID, origin, prior and current lifecycle, scheduling and typed reason.
Queries omit descriptions, comments, attachments, snapshot items, diffs,
logs, evidence, prompts, validation output, provider result IDs and artifact
URLs.

Task lifecycle and the Plane completion effect are independent. The
`plane_sync` object uses `sync_pending`, `synchronized` or `sync_failed`
with M4.5 disposition and a bounded diagnostic category. A rejected or
uncertain Plane effect leaves the task completed. The safe health projection
is written in the effect transaction. A retained task with no exact
completion effect has null sync health.

## List and timeline positions

The list filters `project_id` and `lifecycle_state` are exact. The optional
`author` matches the retained Plane creator ID exactly, with a 256-byte limit.
With an author filter, results are restricted to projects where the caller has
Developer or higher access. Only Developer detail returns the author ID.
The optional `search` matches a literal substring of the Plane work-item ID
or title, case-insensitively, with a 120-byte limit. Search and author are
trimmed and reject control characters. Source data and provider requests
stay outside the list path. Verified Plane work-item reads supply titles,
authors, priorities and the provider update time. Titles are stored as
bounded plain text. Retained tasks preserve null metadata when there is no
qualified observation. See the [Plane work-item attributes](https://developers.plane.so/api-reference/issue/overview).

Lists sort by Plane priority band, then database task creation time and
ascending task UUID. Urgent, high and medium occupy distinct bands. Low,
explicit none and unknown share the final band. Timeline pages sort by
ascending per-task revision. Default page size is 25 and maximum is 100.
The server encodes a continuation only when it observes another row.

Tokens are canonical versioned base64url with a HMAC-SHA-256 tag. The scope
digest includes the exact collection or stream, organization, relevant
project or task, audience and ordering. Lists also bind normalized
filters. Maximal encoded size is 512 bytes. A bad token yields
`400 invalid_request` for REST. Fresh authorization precedes every
successful page. A key retained in the mounted key configuration can
verify tokens emitted by another replica. Keep positions only within the
current organization and audience.

Lists are live keysets. Inserts after the boundary can be returned while
inserts before it appear on refresh. A priority/filter change can move a
record across the boundary in either direction. Deduplicate by task ID
and reload to obtain a current first page. Timeline ordering is independent
of event timestamps and tie-breaks by the unique task revision itself.

## Commands and operation progress

The command uses the authenticated browser CSRF middleware, JSON, one
`If-Match: "rev-N"`, one `Idempotency-Key`, and a body containing
`expected_state`. It binds the key to actor, organization, task and
command kind. Revision and lifecycle expectation participate in the
fingerprint. Replay checks current authorization before returning the
original receipt. Changed input under that identity yields
`409 idempotency_key_reused`. Exact replay uses the retained command identity
for the lifetime of the task. A stale revision yields `412 revision_conflict`,
a wrong lifecycle with the current revision yields `409 invalid_transition`,
and an omitted ETag yields `428 precondition_required`. Authorized state
and precondition failures include the current `ETag` and a comma-separated
`X-Linex-Allowed-Actions` header, empty when no action applies. The error body
uses the standard envelope.

An accepted command receives `202`, `Location`, operation ID and
accepted revision after the command and its transition commit. A queued
operation remains `accepted` until its linked internal job settles.
`applied` means its authorized transition or linked job committed.
`failed` exposes `task_work_failed` when the job dead-lettered or the
command transition recorded an invariant violation. `superseded` means
the linked job finished as stale. Operation timestamps come from persisted
command, event or job facts and its links use the same tenant scope. The
receipt carries no provider completion claim.
Merge adds `expected_head` and compares it to the current retained verified PR
observation. Acceptance queues independent merge verification. Developer detail
and conflict headers expose the actions permitted by the same reducer used for
command acceptance.
Start and Continue are aliases for the existing Plane-origin task. Steer
normalizes line endings and trims the bounded instruction. Start, Continue,
Steer, Retry and Restart require a Plane eligibility observation bound to the
current project revision and sampled by PostgreSQL in the prior two minutes.
The project setup observation that qualified it must still be within its
existing five-minute window. [ADR-0030](../adr/0030-task-eligibility-setup-freshness.md)
An accepted new setup operation invalidates ticket proofs from earlier
operations, even while both timestamps are fresh. The next qualified
signed delivery can establish a proof after setup succeeds. Allowed actions
can change while the task ETag stays the same.
[ADR-0031](../adr/0031-task-eligibility-setup-operation.md)

Commands that require project readiness also check the setup operation's
GitHub binding. A committed installation or selected-repository removal
invalidates it immediately. GitHub catalog changes that supersede its
recorded provider observations also invalidate it. A new setup admission
can record the current binding. Cancel keeps its existing eligibility.
[ADR-0032](../adr/0032-task-github-binding-invalidation.md)

Browser command acceptance always checks the current project binding and
the persisted ticket proof. A trusted application caller can supply a
separate ticket observation to veto a command. Retry with potential retained
branch history requires trusted ancestry alongside the persisted ticket proof.
Browser request bodies carry command intent and expected state.
An authorized command can refresh a missing or expired Plane proof when its
other prerequisites are current. The Manager audits credential checkout,
reads only the configured work item against the shared connection budget,
and rechecks the original session, capability, revision and setup before
using the result. The action snapshot reports current proof status. On an
idle task, a command submission can qualify an action that needs a refresh.
An exhausted connection budget returns `429 provider_rate_limited` with
`Retry-After`.
[ADR-0033](../adr/0033-browser-task-plane-eligibility-refresh.md)
An independently authorized, leased Plane read can renew an unversioned
eligibility observation without changing retained display metadata. Older
observations and loss of a previously known provider timestamp preserve
the existing proof and its expiry. A read using a historical setup label can
monitor the task's lifecycle and clears any positive command eligibility.
Only a read with current setup can establish or renew that proof. Removing a
Plane connection clears its retained eligibility proofs.
[ADR-0029](../adr/0029-plane-task-eligibility-observations.md)
The normal preparation path independently verifies the ticket again before
scheduling.

## Stream protocol

`task_snapshot` contains current operational state and a replay token for
the snapshot revision. `task_event` contains one committed timeline entry
with its audience's projection and a replay token for that revision.
Without `Last-Event-ID`, the client first receives a snapshot. With a
usable ID, the server replays the subsequent revisions and then returns
the current snapshot. Deduplicate timeline entries by their immutable ID.
A replacement snapshot may share a revision with a previously delivered
event or snapshot, including when synchronization changes.

Each writer holds the task lock while advancing the task and appending
its event. The revision in the initial snapshot is the cutoff and later
reads begin strictly after it. An in-flight writer cannot commit a lower
revision after a higher one became visible. Every poll reads committed
state from PostgreSQL, so replicas require only the shared database
and signing configuration. A missing revision, invalid or substituted
token, position ahead of current, or more than 1,000 missing revisions
causes a `resync` control frame and closes the stream. The Manager checks
the replay bound before sending an initial snapshot or a buffered event.
The client clears the prior position and reconnects for a fresh snapshot.

The stream checks the original session in the same transaction as the
current organization, project and audience checks before yielding protected
frames, including buffered replay. Stream checks do not advance session
inactivity time. A change to the durable organization authorization
generation closes the connection. The idle poll interval is one second
with a two-second timeout for its DB checks. Idle streams send a comment
heartbeat after 15 seconds. Each client retains at most one replay page
of 32 events and releases database connections before yielding data.
Streams produce data only when the transport polls them. Admission is
limited to 100 open streams per Manager. Shutdown closes idle streams via
a watch signal. The Manager stops waiting for HTTP connections after ten
seconds, including peers that have stopped reading.

The integration fixture confirms that a committed delivery failure produces a
replacement snapshot at the same task revision. A Viewer sees the redacted
health through REST, an open stream, and a replay on another pool. The task
stays completed in all three responses.

The browser client should associate all requests, stream iterators,
stored replay positions and rendered data with an organization ID and
route generation. Abort and discard those values on context change.
After each await, check that both values still match before using a
response, presenting feedback or navigating. Handle `resync` by closing
the existing iterator and reconnecting without a prior position. After an
ordinary disconnect, reconnect using the most recently applied ID from
the exact stream. Use the generated SSE transport for credentialed
fetches. Its `onSseEvent` callback supplies the frame name and ID.
A wrapper that tracks the last applied frame can set `sseMaxRetryAttempts`
to `1` and manage reconnects itself. Pass each request a fresh abort
signal and construct a fresh header set when clearing a replay position.
Complete browser behavior belongs to M9.2.

## Handoff

M4.7 uses the real task transition, queue, outbox and stream paths in the
walking skeleton. The committed task event identity carries organization,
project, task, event ID and revision for later idempotent notification
handling. The same event has the same identity across replicas. The
candidate reader rechecks the recipient's current task authorization,
including when the caller supplies a previously issued grant.
M9.3 owns the complete setup and integration UI and uses the existing
readiness blockers. M9.4 owns notification storage, retention,
recipient authorization at delivery, inbox behavior, audit browsing and export.
M9.5 owns provider operations and dashboards.
The live Plane comment adapter still reports unsupported.

Migration 21 adds operational task metadata, keyset indexes, the forced-RLS
completion health and GitHub binding projections, and the approved task-scoped
Plane refresh policies and audit action. Migrations 1–21 and their executable
bindings are frozen.
Tasks with potential branch history require trusted Git ancestry proof
before retry. M8.2 and M8.5a own live Git branch and ancestry verification.
