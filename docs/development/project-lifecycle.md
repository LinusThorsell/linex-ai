# Project mappings and lifecycle

M3.4 extends the project identity introduced by ADR-0014. Deploy forward migration
**12** before starting the Manager. Migrations 1–11 are unchanged and mechanically
frozen. The Manager requires exact schema 12. Rollback uses a compatible binary
or a verified restore; no database reset or historical checksum rewrite is an
upgrade path. [ADR-0019](../adr/0019-project-mappings-and-logical-lifecycle.md)
records the implementation boundary.

A draft may have no mappings. A configured v1 project has one selected mapping
row containing exactly one Plane project and one GitHub repository. Composite
foreign keys bind each selection to its organization, connection and discovery
identity. Plane workspace identity is also constrained. GitHub numeric IDs are
transported as exact decimal strings, including IDs above JavaScript's safe
integer range.

## Authority and API

Every request authenticates the current user and organization. Configuration
requests establish project visibility and organization ownership before checking
the Operator capability, so an assigned Viewer cannot use a different
organization URL to retrieve a project's operational fallback.

| Operation                                                      | Owner                             | Operator          | Developer/Viewer  | Scoped Platform Administrator            |
| -------------------------------------------------------------- | --------------------------------- | ----------------- | ----------------- | ---------------------------------------- |
| List/view operational project metadata                         | All organization projects         | Assigned projects | Assigned projects | Explicit organization and audited reason |
| Create project                                                 | Yes                               | No                | No                | Yes, audited                             |
| Read/edit configuration and select existing provider resources | Yes                               | Yes               | No                | Yes, audited                             |
| Enable/disable                                                 | Yes                               | Yes               | No                | Yes, audited                             |
| Delete/recover/restore                                         | Yes                               | No                | No                | Yes, audited                             |
| Manage organization connection credentials                     | Existing Owner connection service | No                | No                | Existing audited administration service  |

Ordinary management routes use
`/api/v1/organizations/{organization_id}/projects`; administration uses the
separate `/api/v1/admin/organizations/{organization_id}/projects` family with
`X-Linex-Admin-Reason` on every protected read and mutation. No HTTP boolean can
select the administrative access plane.

| Method/path relative to that family                         | Contract                                                                 |
| ----------------------------------------------------------- | ------------------------------------------------------------------------ |
| `GET /`                                                     | Assigned/Owner project keyset page, default 25 and maximum 100           |
| `POST /`                                                    | Normalized display name, required `Idempotency-Key`, draft result        |
| `GET /{project_id}`                                         | Owner/Operator configuration, selected IDs, readiness blockers and ETag  |
| `PATCH /{project_id}`                                       | Name plus complete mapping selection or null, required `If-Match`        |
| `GET /{project_id}/provider-choices?provider=plane\|github` | Current safe discovery pages; no credential values or protocol envelopes |
| `POST /{project_id}/state`                                  | `enable` or `disable`, required `If-Match`                               |
| `DELETE /{project_id}`                                      | Exact typed current name, required `If-Match`, minimal recovery result   |
| `GET /{project_id}/recovery`                                | Owner/Admin-only minimal deleted metadata                                |
| `POST /{project_id}/restore`                                | Required `If-Match`, restore to disabled                                 |

The existing `GET /api/v1/projects/{project_id}` remains a distinct Viewer-safe
projection: ID, name, lifecycle, revision and creation time, with an ETag. It has
no provider selections, source content, credentials, logs or artifacts. Existing
project-role routes and their capabilities remain intact.

Creation fingerprints include normalized name, organization, actor, access plane
and normalized administrative reason. Exact replays return their original result
only while the project remains ordinarily readable. Conflicting reuse returns 409. Expired-key replacement happens under its exact advisory lock using
PostgreSQL time, independently of backlog cleanup. Mutations compare positive
revisions; a stale revision returns 412. Framework extraction failures use the
stable `ApiError` envelope, and invalid or mismatched identifier paths are
non-enumerating.

## Lifecycle and readiness

| State      | New scheduling                           | Ordinary reads     | Configuration/remapping                                                             | Exit                                                      |
| ---------- | ---------------------------------------- | ------------------ | ----------------------------------------------------------------------------------- | --------------------------------------------------------- |
| `draft`    | Denied                                   | Authorized roles   | Editable; nonterminal-task guard applies                                            | Validate and enable, disable, or Owner/Admin delete       |
| `enabled`  | Requires current readiness and authority | Authorized roles   | Name edits and same-resource snapshot refresh; disable before destructive remapping | Disable or Owner/Admin delete                             |
| `disabled` | Denied                                   | Authorized roles   | Editable; nonterminal-task guard applies                                            | Validate and enable, or Owner/Admin delete                |
| `deleting` | Denied immediately                       | Denied immediately | Denied                                                                              | Owner/Admin restore strictly before the database deadline |

A partial unique index permits at most one enabled project for a Plane
connection/workspace/project tuple. Deferred relational bindings keep the
mapping's lifecycle and project head consistent in one transaction, and an
enabled head must have a mapping. GitHub selections deliberately have no
project-unique constraint. Repository-only routing always fails: M4/M8 must
resolve persisted project/task/branch/PR identity and reject ambiguity.

Selection offers only the latest complete successful Plane discovery for the
current connection/workspace/credential revision. A later complete empty snapshot
invalidates earlier choices; a failed or partial snapshot does not fabricate an
empty selection. Same-resource discovery refresh is not destructive remapping.
An unchanged unavailable mapping can be retained while editing a name, with its
readiness blocker preserved. GitHub selection does not imply initialization or
permission readiness: unchecked, empty, denied, archived or disabled repositories
cannot become ready merely by being selected.

[M3.5 settings validation](project-settings.md) supplies its blocker only after a
validated immutable snapshot has current mappings, selected states and a target
branch. Plane setup/webhooks/labels/state verification (M3.6), healthy Codex
credentials, machine selection and secret validation remain explicit blockers. Production enablement remains refused until authoritative validators
supply every prerequisite. A suspended organization cannot enable work through
administrative recovery authority either. There is no public success override or
healthy fake.

## Deletion, recovery and later consumers

Deletion checks fresh Owner/Admin authority and the current revision under the
organization/project locks. Exact typed-name confirmation advances the project
revision and grant generation, records cancellation of queued and active work,
and appends audit plus an immutable lifecycle record atomically. Disabling records
queued cancellation only; active work may finish. Role assignments are retained
through project recovery, while membership removal/promotion still explicitly
revokes and audits dormant assignments.

Restrictive project and role RLS fences deny ordinary reads of deleting projects.
Recovery uses a separate repository operation installing one exact recovery ID;
normal transaction entry clears it and all configuration/maintenance settings.
Only the minimal recovery DTO is returned. Malformed recovery IDs fail closed.

The recovery deadline is exactly seven days from database-observed deletion time.
Restore reads fresh PostgreSQL time after locks, excludes the exact deadline,
returns `disabled`, and never lowers the grant generation or undoes cancellation.
The saved project ID/recovery URL is sufficient to inspect and restore through
the UI. The browser clock is never authority. Organization connections remain
available to their other projects. Physical purge and tombstones remain M9.6a.

The explicit integration contracts are:

- `ProjectWorkInterlock`: schema 13 has no task persistence, explicitly represented
  by `BeforeTaskPersistence`. M4 must replace that adapter observation with the
  authoritative nonterminal-task query under the same project lock. Nonterminal
  includes awaiting feedback/review, regardless of worker occupancy; only
  completed, canceled and failed tasks are terminal. Domain tests already reject
  destructive remapping for every positive interlock count.
- `ProjectLifecycleBarrier` and append-only `project_lifecycle_records`: later
  orchestration must consume the persisted cancellation boundary through its
  authorized tenant-system repository and normal cancellation path. A queued
  intent accepted before a disable barrier cannot revive after re-enablement.
  Delete barriers cover active work too. No job, outbox, execution or worker
  implementation is introduced here.
- `grant_generation`: M5 and execution-capability consumers must check the current
  project generation and ordinary access under the project lock. Old grants stay
  invalid after restore. This supplements current RBAC and the assignment,
  worker-generation and execution-capability fences in ADR-0002; it replaces none
  of them.

## Verification map

| Acceptance area                                                                                                                                                                                               | Evidence                                                                                               | Target                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------- |
| Lifecycle, deadline boundaries, exact confirmation, stale revision, remap counts                                                                                                                              | `domain::project::tests`                                                                               | `make test-unit`                                           |
| Current role matrix, provider snapshot/version facts, mandatory blockers, canceled intents/grants and shared-repository ambiguity                                                                             | `application::projects::tests`                                                                         | `make test-unit`                                           |
| Real role/current-authority checks, replica idempotency, expired exact-key replacement with backlog, audit rollback, delete/restore, dormant role cleanup                                                     | `postgres_m3_4_contract`                                                                               | `make test-integration`                                    |
| Same GitHub repository in multiple projects, foreign selections and plaintext-key denial, stable provider pages, independent-pool enabled uniqueness, missing enabled mapping and malformed deletion metadata | `projects/mapping_tests.rs` within the same contract                                                   | `make test-integration`                                    |
| Representative project/provider plans, exact catalog/ACL/RLS, every migration prefix, fixed helper boundary and frozen migrations                                                                             | Production query constants, schema-12 catalogs and existing PostgreSQL/freeze suites                   | `make test-integration`, `make lint`, `make compose-smoke` |
| Real browser session/CSRF/API/application/database lifecycle, wrong-organization Viewer fallback, safe IDs and administrative reason                                                                          | Project extension of `plane_connection_vertical_contract`                                              | `make test-integration`                                    |
| Exact schemas, conditional headers, numeric-ID strings, safe projections and real mounted paths                                                                                                               | `project_contract_has_scoped_choices_exact_ids_and_explicit_lifecycle_preconditions`, Viewer snapshots | `make test-unit`, `make generate-check`                    |
| Selection discriminators, keyset reloads, keyboard/axe, typed deletion/recovery, delayed reads/CSRF/mutations/route changes                                                                                   | `manager-ui/tests/e2e/projects.spec.ts`                                                                | Svelte autofixers, `make lint`, `make test-e2e`            |

The direct concurrent enable test isolates the real runtime-role unique-index and
transaction mechanism with synthetic persisted provider records. Domain tests
qualify the ready transition separately; real API tests prove production still
rejects missing prerequisites. These tests do not claim actual credentials,
machines, setup, tasks or live-provider readiness. Gate results and review closure
are recorded in the M3.4 implementation and traceability records, not inferred
from this verification map.

Project edits require an explicit `mappings` field: send the saved object to retain
selections or `null` to clear them. Omission is rejected before persistence.
Name-only browser edits retain the saved Plane discovery ID even when a newer
discovery lists the same project and the saved GitHub selection is unavailable.

## M3.6 setup extension

[Project setup and readiness](project-setup.md) documents the new project-scoped verification flow, migration 14, current-observation and authorization fences, later readiness blockers and owner-approved webhook 503 boundary. Existing connection/settings history and authority boundaries remain binding. The [acceptance map](m3-6-plan.md) tracks the new contract, runtime-role, HTTP and browser checks; it does not claim later ingestion or execution is implemented.
