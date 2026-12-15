# Immutable project settings

M3.5 extends the project aggregate from M3.4 under
[ADR-0020](../adr/0020-immutable-project-settings.md). The editor is available at
`/organizations/{organization_id}/projects/{project_id}/settings`; the matching
organization-scoped administrator route requires the existing audited reason.
Owners and assigned Operators can read and save configuration. Developer and
Viewer operational responses contain no settings, scripts or instructions.

## Revisions and conditional saves

A draft without saved settings has no head. Its current response supplies a full
`initial` document and trusted resolution defaults. The first successful save
creates revision 1. Later saves append consecutive project-scoped numbers; UUIDv7
identities provide stable references. Each revision retains its author,
PostgreSQL-observed UTC timestamp, project grant generation, normalized requested
settings, default inputs, effective values, and the exact M3.4 provider mappings.
History never resolves against current defaults or current mappings.

`GET /api/v1/organizations/{organization_id}/projects/{project_id}/settings`
returns the current **project aggregate** numeric `revision` and strong
`ETag: "rev-N"`. Save with PATCH to the same URL, that `If-Match`, and:

```json
{
  "expected_settings_number": null,
  "requested": { "...": "complete document returned as initial or head.requested" }
}
```

`expected_settings_number` is null only before the first save; otherwise it is
`head.number`. The example above describes the envelope, not a valid abbreviated
settings document. Omitting a required field or supplying an unknown field is a 400. Missing `If-Match` is 428, malformed or weak conditions are 400, and either
stale aggregate revision or stale settings number is 412. A repeated successful
PATCH with its original condition is stale and cannot append twice; this
conditional replacement does not allocate an idempotency record.

The organization/project locks serialize settings, mappings, lifecycle and current
authority. A mapping change after settings exist also appends a settings snapshot
inside the same project edit transaction. Name-only edits retain the head.
A stale editor therefore cannot save over a remap, delete or restore. An invalid
write or late audit failure rolls back the revision, head and project revision
together. Audit stores revision IDs/numbers and reference counts, never script or
instruction text.

History at `/settings/history` uses project-, organization- and access-plane-bound
opaque cursors, validated against an existing immutable revision. The default is
10 revisions and the maximum is 25 per page. The initial settings request limit is
400 KiB. Errors retain the exact `ApiError` envelope. A 422 can additionally carry
`X-Linex-Validation-Field`, a static field identifier exposed through CORS; it
never contains submitted content or Bash diagnostics.

## Normalization and defaults

PATCH replaces the complete settings document. Partial merge patches are not
accepted. Every field, including nullable fields, must be present. `inherit` is
`{"mode":"inherit"}` and an override is
`{"mode":"override","value":...}`. A missing override value, null inheritance
object or extra inheritance property is invalid. An explicit empty instruction
override stays an override. Saving a loaded document never silently turns an
override into inheritance.

| Setting                             | Inherited/default value and validation                                                                                                                                                                                           |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Plane/GitHub selection              | M3.4 owns selection and guards; each settings revision snapshots it. The editor links to project mapping configuration.                                                                                                          |
| Trigger label                       | `linex`; trimmed, nonempty, no controls, at most 255 UTF-8 bytes.                                                                                                                                                                |
| In Progress / Done                  | Explicit nullable selections; present non-null values are trimmed, nonempty, control-free and bounded to 255 bytes. Provider verification remains M3.6.                                                                          |
| Target branch                       | Inherit the selected repository's observed default branch, or explicit override; null means unresolved. The bound is 256 UTF-8 bytes, matching repository metadata. Git reference syntax is validated without contacting GitHub. |
| Workflow files                      | Reject by default; explicit allow/reject policy. Actual provider permission and execution checks remain assigned to setup/runtime packages.                                                                                      |
| Merge / branch cleanup / submodules | Squash, delete merged branches enabled, public recursive submodules disabled.                                                                                                                                                    |
| Machine                             | Explicit inherit/override, with nullable selection. No organization machine is fabricated before its owning package supplies one. Resource fields are bounded strings, not provider enums.                                       |
| Codex model / effort                | Nullable bounded requested identifiers; no discovery, health or execution-time fallback success is claimed.                                                                                                                      |
| Agent instructions                  | Inherit empty text; maximum 32 KiB measured as normalized UTF-8 bytes.                                                                                                                                                           |
| Script bodies                       | Optional empty Bash text; maximum 64 KiB each. Preserve whitespace and normalize CRLF to LF; reject NUL. No execution occurs during configuration.                                                                               |
| Script timeouts                     | Bootstrap 1,200s, app start 600s, validation 1,800s, app stop 300s. Each explicitly inherits or overrides.                                                                                                                       |
| Evidence                            | `auto`, with `required` and `disabled` overrides.                                                                                                                                                                                |
| Retention / concurrency             | Deployment defaults 30 days and 1; inclusive effective bounds 1–90 and 1–5.                                                                                                                                                      |
| Secrets                             | At most 100 grant/version reference pairs plus nullable POSIX environment names and explicit stages; no values or ciphertext.                                                                                                    |

Model and effort identifiers are trimmed, nonempty when selected, and allow
ASCII letters, digits, `-_.:/`, bounded to 128 and 64 bytes respectively. Machine
fields are trimmed nonempty control-free strings bounded to 255 bytes each.
Instructions and scripts preserve all other whitespace. Optional model/effort,
state and branch values use explicit null to clear; an empty identifier is
invalid. A script is cleared with an empty body. Stage arrays are sorted and
deduplicated. References are sorted by grant/version, environment name and stage
set. Exact duplicate records are refused. One grant/version can be mapped to
multiple environment names, and one name can use different bindings in disjoint
stages. Different grant/version bindings for the same name in overlapping stages
are refused; repeated identical bindings are unambiguous. Registry-only references
cannot select environment stages. Environment stages default to an explicitly empty
array; selecting one warns that repository code and Codex can read/exfiltrate the
value when M5 later authorizes its use.

The product owner approved deployment-configured timeout bounds with defaults
**1–7,200 seconds** on 2026-10-29. Set
`LINEX_SCRIPT_TIMEOUT_MIN_SECONDS` and `LINEX_SCRIPT_TIMEOUT_MAX_SECONDS` in trusted
deployment configuration. Bounds must contain the four specified stage defaults:
minimum 1–300 and maximum at least 1,800 seconds. Each immutable revision records
the bounds used to validate it. M9.5 owns later revisioned platform administration;
this package adds no platform settings UI. Retention/concurrency deployment
settings are similarly captured at resolution time.

## Bash parser and readiness

The Manager's trusted adapter resolves its Bash executable from the host's trusted
PATH, clears the child environment, parses stdin with
`bash --noprofile --norc -n` from `/`, and discards both output streams. A two-second
bound includes semaphore admission and parsing; at most four parser subprocesses
run per Manager. The child is killed when validation is canceled or times out.
There is no shell interpolation of submitted content, startup-hook inheritance,
repository cwd, or script execution. Bash is declared in root `shell.nix` and is
present in the pinned Debian-based Manager development image.

A saved, validated snapshot with current mappings, selected states and target
branch supplies M3.5's settings validation. Plane webhook/label/state verification,
Codex health, machine availability and secret validation remain explicit blockers.
There is no public success override and no production parser/provider fake.
Unverified secret references cannot enable work.

## Task and secret consumer contracts

`TaskSettingsPin` owns an exact `SettingsRevision`; `for_retry` and `for_revision` retain it without
resolving defaults. `pin_latest_settings` applies the initial/restart policy to a
freshly loaded head and rejects mismatched organization/project, disabled/deleting
projects and incomplete readiness. It is an application policy contract, not an
HTTP operation or a task persistence implementation. M4 must call it inside its
authorized task transaction, acquiring the existing actor/organization locks and
then the project lock before task locks. It must load the latest
head there for initial/restart, and persist the reference before releasing that
lock. Ordinary retries/revisions retain the task's reference. Current authority,
eligibility, cancellation and grant-generation fences still apply to later work;
a retained pin is never an authorization proof.

Future consumers reference either unique
`(organization_id, project_id, id)` or
`(organization_id, project_id, number)` keys in `project_settings_revisions`.
Runtime has no UPDATE or DELETE privilege on history. M4.1 supplies actual task/execution
foreign keys, and M9.6a owns authorized purge after reference/retention obligations.
No task, execution, worker, outbox or purge table is introduced here.

M5.4 must independently resolve every `SecretGrantId`/`SecretVersionId` against
current tenant/project authority, kind/scope, immutable value version, revocation
and the current project `grant_generation` under the project lock. Settings only
capture references and that generation. Project restore preserves old history and
does not restore old grants. M5 must reject an old generation before queued work
or an unstarted stage receives a value, while honoring the specified already
exposed process behavior. There is no secret registry/value access in M3.5.

## Verification map

| Acceptance                                                                                                                            | Regression evidence                                                                          | Target                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Defaults, explicit inheritance, complete documents, UTF-8, bounds, normalization                                                      | Domain `project_settings::tests`; transport DTO round-trip/omission/null/unknown-field tests | `make test-unit`                                           |
| Bounded parsing without code execution                                                                                                | `syntax_is_checked_without_any_execution_or_expansion`                                       | `make test-unit`                                           |
| Immutable resolution and initial/retry/restart policy                                                                                 | `initial_retry_and_restart_keep_exact_immutable_resolution`                                  | `make test-unit`                                           |
| Forced two-pool conflict, rollback, update/delete denial, history/default/mapping retention, roles/revocation/deletion/pool isolation | `postgres_m3_5_contract` and its mapping/query-plan subcontracts                             | `make test-integration`                                    |
| Real HTTP/session/CSRF/RBAC/SQL/Bash, headers, malformed input, non-enumeration, safe Viewer DTO and admin reason                     | Settings extension of `plane_connection_vertical_contract`                                   | `make test-integration`                                    |
| Clean/upgrade migrations, exact catalogs/grants/RLS/routines/freeze, representative indexed history                                   | Existing PostgreSQL contract entry points plus schema-13 settings catalog                    | `make lint`, `make test-integration`, `make compose-smoke` |
| Generated client and public compatibility                                                                                             | Rust OpenAPI contract and two-run generation                                                 | `make generate`, `make generate-check`                     |
| Editor save/conflict/history, keyboard/axe/mobile and delayed organization/route/CSRF responses                                       | `project-settings.spec.ts` and changed-component autofixers                                  | `make lint`, `make test-e2e`                               |

Gate results belong in the M3.5 implementation record. This map identifies the
required checks and does not by itself claim package completion.

## M3.6 setup extension

[Project setup and readiness](project-setup.md) documents the new project-scoped verification flow, migration 14, current-observation and authorization fences, later readiness blockers and owner-approved webhook 503 boundary. Existing connection/settings history and authority boundaries remain binding. The [acceptance map](m3-6-plan.md) tracks the new contract, runtime-role, HTTP and browser checks; it does not claim later ingestion or execution is implemented.

## M4.1 persistence consumers

[Task and execution persistence](task-execution-persistence.md) documents schema
15 and exact settings/retention foreign keys, immutable attempt snapshots,
ordinary pin retention and restart-head binding. Only safe relational head
metadata gains workflow SELECT; source-containing revisions retain configuration
RLS. Full eligibility, readiness and transition decisions remain M4.2–M4.3.

## M5.4 secret registry extension

The [secret registry contract](project-secrets.md) defines project approval,
attachment, execution pins, and revocation. Settings saves resolve each grant
and immutable version under the project lock. Attachments use metadata the
current project role can see. Existing unverified references from schema 27
retain their history and require a new settings revision with current grants.
