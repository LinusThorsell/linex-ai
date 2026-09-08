# Linex AI — Product and Technical Specification

Status: implementation-ready v1 specification

Language: English

License: PolyForm Shield 1.0.0

Copyright holder: Linus Thorsell

## 1. Purpose of this document

This document is the authoritative product and architecture specification for Linex AI v1. It is intended to be sufficient for an implementation agent to design, build, test, and document the system without inventing product policy.

The keywords **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY** are normative. When implementation details are not prescribed, prefer the smallest design that preserves the security invariants, extension points, and acceptance criteria in this document.

If implementation work uncovers a conflict between requirements, apply this precedence order:

1. Tenant isolation, credential isolation, and authorization invariants.
2. Deterministic state and independently verified outcomes.
3. Preservation of user work and auditability.
4. Product behavior described in this document.
5. Implementation convenience.

Do not silently weaken a higher-priority requirement. Record a short architecture decision and surface the conflict instead.

## 2. Product definition

Linex AI is a managed, multi-tenant SaaS that turns eligible work items in an issue tracker into reviewed pull requests produced by autonomous coding workers.

The v1 user journey is:

1. A developer writes a Plane work item and applies the configured Linex trigger label.
2. Linex validates eligibility and creates exactly one durable task.
3. A disposable Hetzner worker performs a read-only readiness pass.
4. If the work is ready, that worker implements it, validates it, commits it, and pushes a branch.
5. Linex independently verifies the result and creates or updates a GitHub pull request.
6. Humans steer the work through Plane or GitHub comments and reviews.
7. After a current human approval and an authorized `/linex merge`, Linex merges using the configured method. A human may also merge directly when GitHub permits it.
8. Linex records completion, updates Plane, removes the worker, and retains the configured evidence and audit history.

The product is initially invite-only. A Platform Administrator creates organizations; Organization Owners then manage their projects, members, integrations, and credentials.

### 2.1 Target users

The primary users are individual developers and small engineering teams. The code and data model MUST nevertheless support future larger organizations, multiple Manager replicas, and additional providers without a rewrite of core workflow logic.

### 2.2 V1 goals

- Run useful, end-to-end coding tasks with minimal manual orchestration.
- Keep every organization, project, source artifact, log, and credential isolated.
- Let Codex work freely inside a disposable machine without granting it control of Linex infrastructure.
- Make Manager state deterministic even when providers, workers, webhooks, and AI output are duplicated or unreliable.
- Make cancellation, retries, feedback loops, and process crashes recoverable.
- Provide a clear UI for setup, task monitoring, logs, evidence, and administrative recovery.
- Keep provider-specific behavior behind explicit ports so later providers remain practical.
- Run locally using Docker Compose and deploy as independently scalable Manager and UI services.

### 2.3 Explicit non-goals for v1

- Self-hosted Linex distributions or self-service organization creation.
- Providers other than Plane Cloud, GitHub, Hetzner Cloud, Codex, and S3-compatible storage.
- Multiple repositories attached to one project.
- Private Git submodules.
- Arbitrary external MCP servers, plugins, or user-installed skills.
- A general-purpose secrets manager or deployment system.
- Permanent warm workers, cross-organization server reuse, or a public SSH service.
- Public preview environments, SSH tunnels, or stable worker egress IPs.
- Billing, subscriptions, metering invoices, or spending enforcement.
- Email notifications.
- Localization beyond English.
- Full event sourcing, Kubernetes, Redis, or a separate message broker.
- Bundled Grafana, Prometheus, Sentry, or production database-cluster management.
- Antivirus scanning of attachments.
- Automatic state repair based on AI judgment.
- Force pushes or signed commits. Repositories that require signed commits are incompatible with v1 and MUST be flagged during setup or execution.

Future features are discussed only to preserve extension points; they MUST NOT be partially implemented in v1.

## 3. Core terminology and resource hierarchy

- **Platform Administrator**: a globally privileged Linex operator configured by immutable GitHub numeric user ID. Initially this is the product owner only.
- **User**: a person authenticated through GitHub OAuth.
- **Organization**: the tenant and primary security boundary.
- **Project**: an organization-owned automation configuration. In v1 it selects exactly one Plane project and one GitHub repository.
- **Task**: the durable Linex lifecycle corresponding to one Plane work item.
- **Execution**: an immutable attempt to make progress on a task.
- **Worker**: an on-demand Hetzner server plus the trusted Linex Supervisor and untrusted agent workload.
- **Credential**: an encrypted organization connection to ChatGPT/Codex or an API key.
- **Secret**: an encrypted registry credential or explicitly agent-accessible environment value.
- **Provider connection**: an organization-scoped connection to Plane or an installation of the GitHub App.
- **Evidence**: screenshots or other approved visual proof produced by an execution.

The v1 hierarchy is:

```text
User ──< OrganizationMembership >── Organization
                                      ├── PlaneConnection(s)
                                      ├── GitHubInstallation(s)
                                      ├── one active Codex credential
                                      ├── Secret(s)
                                      └── Project(s)
                                           ├── one selected Plane project
                                           ├── one selected GitHub repository
                                           ├── ProjectRoleAssignment(s)
                                           ├── immutable SettingRevision(s)
                                           └── Task(s)
                                                ├── Execution(s)
                                                ├── Event(s)
                                                └── Artifact(s)
```

The schema SHOULD use mapping entities rather than embedding provider identifiers directly into Project so that multiple repositories or provider resources can be introduced later. The v1 domain invariant still permits exactly one of each selected mapping.

All internal IDs MUST be UUIDv7. All persisted timestamps MUST be UTC with timezone-aware database types. User-facing timestamps MAY be rendered in the browser's locale.

## 4. Roles and authorization

### 4.1 Authentication

- GitHub OAuth is the only human authentication method in v1.
- OAuth login and GitHub App installation are separate integrations.
- Request only `read:user` and `user:email` (plus OAuth defaults) for stable GitHub numeric identity, profile, and verified email discovery. Human login MUST NOT request repository access; repository operations use the GitHub App.
- GitHub numeric user ID is the permanent external identity key. Email is not an identity key.
- Anyone whose GitHub account satisfies GitHub's verified-primary-email prerequisite MAY authenticate. Linex MUST surface that provider prerequisite as a safe, actionable error rather than retrying or weakening identity discovery. A user with no organization memberships sees an authenticated no-access screen.
- If GitHub issues a token but the subsequent complete email snapshot contains no verified address, the user MAY authenticate but MUST NOT be added to an organization or linked to a Plane identity until the identity requirement is satisfied.
- Adding a member means selecting an already-existing Linex account using an exact verified-email match. V1 does not send invitation emails and MUST NOT expose a global user directory or partial-email search.
- If a user's GitHub email changes, an existing explicitly verified Plane identity link remains until an authorized person removes it.
- After retrieving and normalizing numeric ID/profile/verified emails during login, discard the GitHub OAuth access token in v1; Linex does not need a durable human repository token. A later login repeats OAuth.

### 4.2 Sessions

- Use opaque, server-side sessions in secure, `HttpOnly`, `SameSite=Lax` cookies.
- Production cookies MUST use `Secure` and a narrowly scoped domain/path.
- Session inactivity timeout: 7 days.
- Absolute session lifetime: 30 days.
- Rotate the session ID after authentication and privilege changes.
- Logout, account suspension, membership removal, and relevant security changes MUST support immediate server-side invalidation.
- State-changing browser requests MUST have CSRF protection appropriate to cookie authentication.
- OAuth state, PKCE where supported, redirect allowlists, and replay protection are mandatory.

### 4.3 Role model

Organization membership has one of these roles:

- **Owner**: administrator for the organization and every project.
- **Member**: no implicit project access. Access comes from a project role.

Each Member has at most one role per project:

- **Operator**: configure project behavior and integrations selected by the project; includes Developer and Viewer abilities.
- **Developer**: start, cancel, retry, restart, steer, and request merges; includes Viewer abilities.
- **Viewer**: view project/task status but not source-containing logs, evidence, or actions.

An organization MAY have multiple Owners. The final Owner MUST NOT be removed or demoted. A Member MAY belong to the organization without access to any project.

### 4.4 Permission matrix

| Capability | Platform Admin | Owner | Operator | Developer | Viewer |
|---|---:|---:|---:|---:|---:|
| Access any tenant for support/administration | Yes | No | No | No | No |
| Create/suspend/delete organizations | Yes | No | No | No | No |
| Assign first organization Owner | Yes | No | No | No | No |
| Manage organization members and Owners | Yes | Yes | No | No | No |
| Create/delete projects | Yes | Yes | No | No | No |
| Configure project settings | Yes | Yes | Yes | No | No |
| Connect/remove organization credentials and provider connections | Yes | Yes | No | No | No |
| Configure/test a selected project's Plane webhook secret | Yes | Yes | Yes | No | No |
| See credential health and masked metadata | Yes | Yes | Yes | No | No |
| Create/update/delete secret values | Yes | Yes | No | No | No |
| Attach an existing secret to a project | Yes | Yes | Yes | No | No |
| View task status and timeline | Yes | Yes | Yes | Yes | Yes |
| View logs, diffs, attachments, and evidence | Yes | Yes | Yes | Yes | No |
| Start/cancel/retry/restart/steer a task | Yes | Yes | Yes | Yes | No |
| Issue `/linex merge` | Yes | Yes | Yes | Yes | No |
| View tenant audit log/export tenant data | Yes | Yes | No | No | No |
| Change platform scheduling/infrastructure settings | Yes | No | No | No | No |

Project roles are hierarchical only as shown. Authorization MUST be checked server-side for every API operation, download, SSE subscription, webhook-derived command, and provider side effect. UI hiding is not authorization.

Viewer task/timeline responses contain operational metadata only: project, external work-item link/identifier/title, status, timestamps, public-safe error code, and state-transition summaries. They exclude issue descriptions/comments/attachments, diffs, logs, evidence, agent prompts/output, validation output, and presigned artifact URLs. Build distinct response projections rather than serializing a full task and hiding fields in the UI.

Membership/role changes take effect immediately for new requests. Manager MUST invalidate affected authorization caches and active SSE subscriptions. Already-issued artifact URLs MUST be short-lived (maximum 5 minutes) so revocation is promptly effective.

Record the actor/authorization decision when accepting a command, but recheck current authority when a delayed high-impact effect executes, especially merge, secret grant/use, project deletion, and organization administration. If authority was revoked meanwhile, cancel that intent with an audited `forbidden` result rather than relying on the old snapshot.

### 4.5 Platform administration

- Platform Administrator identity MUST be configured by GitHub numeric user ID, not email or username.
- The administrator logs in normally through GitHub OAuth. There is no hidden bypass, master password, or impersonation function.
- Every cross-tenant administrative read or mutation MUST be audit logged with the actor, tenant, target, reason when applicable, and request correlation ID.
- Administrators MAY inspect encrypted-secret metadata but MUST NOT retrieve stored plaintext secrets.
- V1 is invite-only: only a Platform Administrator can create an organization and assign its first Owner.
- Platform Administrators MAY suspend users or organizations. User suspension invalidates that user's sessions/commands without canceling tasks authorized by other users. Organization suspension immediately denies tenant access, pauses queued work, requests cancellation of active executions, revokes temporary worker/provider credentials, and preserves retained data for investigation/recovery.
- A user MAY self-delete only when they have no organization memberships. Organization deletion is Platform-Administrator-only in v1.

## 5. Architectural principles

### 5.1 Trust boundaries

Treat all of the following as malicious or accidentally unsafe:

- Repository content and Git history.
- Plane titles, descriptions, comments, and attachments.
- GitHub comments, reviews, workflows, and dependencies.
- Package install scripts, Dockerfiles, Compose files, and applications under test.
- Codex output, structured results, commands, claims, and generated evidence.

The Manager control plane, trusted Worker Supervisor, database, object storage access layer, and provider credential brokers form the trusted computing base. Keep it small.

Codex MAY change any file, execute arbitrary commands, install dependencies, run containers, and access the public internet inside its worker boundary. It MUST NOT be able to obtain:

- Hetzner credentials.
- GitHub App private keys or OAuth secrets.
- Plane API keys or webhook secrets.
- Manager service credentials or reusable worker enrollment credentials.
- S3 credentials.
- Platform encryption keys.
- Another organization/project's data or credentials.
- Host SSH credentials or root access to the trusted supervisor.

Codex necessarily receives the active organization's Codex credential and any environment secret explicitly granted to an agent-accessible stage. The UI MUST warn that malicious repository code can read and exfiltrate these values. Platform secrets must never share this exposure.

### 5.2 Deterministic control plane

AI output is advisory. The Manager MUST independently and deterministically verify every checkable claim before causing an authoritative state transition or external side effect.

Examples:

- Do not trust “tests passed”; run the configured validation command and record its exit status.
- Do not trust “committed and pushed”; inspect the working tree/commit graph, push through the trusted supervisor, then query GitHub.
- Do not trust “PR merged”; query or consume an authenticated GitHub event.
- Do not trust “evidence exists”; validate allowed paths, file type, symlink status, count, and byte limits.
- Do not infer user authorization from comment text; resolve the provider actor to a Linex identity and role.

State changes MUST occur through explicit Rust domain/application transitions. Unexpected transitions or invariant violations fail closed, stop further side effects, create a diagnostic reference, and mark the task `failed` with the `linex:failed` Plane label when possible. Do not let an AI invent a recovery transition.

Business rules, authorization decisions, input validation, lifecycle policy, and workflow orchestration MUST be implemented in the Rust domain and application layers. PostgreSQL persists the resulting authoritative state and enforces defense-in-depth integrity; it MUST NOT be the primary implementation language or callable service interface for business behavior.

### 5.3 Distributed operation

Manager is a modular monolith but MUST be safe to run as multiple interchangeable replicas:

- PostgreSQL is the source of truth for state, queues, leases, sessions, revisions, events, and outboxes.
- S3-compatible object storage is the source of truth for blobs.
- No correctness-relevant state may exist only in process memory or on a replica's filesystem.
- Jobs use database leases, fencing tokens, bounded lease renewal, and idempotent handlers.
- Browser SSE and worker connections MAY terminate on any replica.
- Provider webhooks MAY reach any replica.
- PostgreSQL `LISTEN/NOTIFY` MAY reduce latency but MUST never be required for durability.

## 6. System components

### 6.1 Manager API

A Rust/Axum modular monolith responsible for authentication/RBAC, configuration, provider events, task orchestration, scheduling, worker control, verification, artifacts, audit, and API delivery. Background loops run in the same binary initially, but each MUST use leased database work so it can later move without redesign.

### 6.2 Manager UI

An independently deployable SvelteKit 5 Node service using `@sveltejs/adapter-node`, strict TypeScript, Svelte 5 runes, Tailwind CSS, shadcn-svelte where useful, and a generated TypeScript client based on Manager OpenAPI. It has no database access.

### 6.3 PostgreSQL

PostgreSQL stores authoritative structured state and acts as the durable queue. Redis is not used.

Use explicit SQL migrations, SQLx checked queries where practical, `FOR UPDATE SKIP LOCKED` or equivalent job claims, unique constraints, compare-and-swap revisions, transactional outboxes, and row-level security on core tenant tables. The runtime role MUST NOT own tables or bypass RLS; use a separate migration role. Application RBAC remains mandatory. Platform operations require an explicit audited platform context.

For tenant requests/jobs, begin a transaction and set tenant/user context with transaction-local PostgreSQL settings consumed by RLS; never leave tenant context on a pooled connection. Every background job carries organization ID. Cross-tenant admin repositories are separate explicit interfaces requiring a PlatformAdmin authorization object, not a nullable tenant filter or boolean supplied by HTTP input.

The Rust persistence adapter owns explicit parameterized queries, transaction boundaries, row/advisory locks, compare-and-swap writes, bounded cleanup statements, and PostgreSQL-time reads needed to commit application decisions atomically. Application code MUST NOT invoke user-defined PostgreSQL functions or procedures as repository operations. Stored routines and triggers MUST NOT implement validation policy, authorization, state transitions, idempotency behavior, cleanup policy, or orchestration.

Small side-effect-free SQL helper functions MAY exist only to support RLS policy evaluation where inlining would make the security policy less reviewable or cause recursive policy evaluation. Such helpers MUST NOT perform writes, dynamic SQL, orchestration, or return tenant content; MUST use a fixed safe search path; SHOULD be `SECURITY INVOKER`; and MUST be explicitly allowlisted and catalog-tested. A `SECURITY DEFINER` RLS helper requires documented necessity and adversarial tests. Rust production code MUST NOT call RLS helpers directly. Any other stored routine or trigger requires an owner-approved superseding ADR.

### 6.4 S3-compatible object storage

Object storage contains compressed logs, copied attachments, evidence, and exports through a MinIO/S3 abstraction.

- Compose includes `Manager-MinIO` locally.
- Production may use any compatible external endpoint.
- Do not create a bucket per organization or make buckets public.
- Use opaque, non-guessable keys, not user-controlled names.
- Downloads pass through Manager authorization or short-lived audience-bound URLs.
- Never archive or upload full repositories.

### 6.5 Worker Supervisor and Codex

The Worker Supervisor is a separate trusted Rust binary/crate running as root. It enrolls, prepares the unprivileged workspace, brokers Git/registry operations, controls rootless containers, starts Codex/scripts, enforces limits, validates outputs, uploads artifacts, and cleans up.

Codex runs as unprivileged `linex-agent`, owns the working tree, and has no sudo. It may work broadly inside that boundary.

### 6.6 Provider ports

Core application code depends on provider-neutral ports:

- `TicketProvider` → Plane Cloud.
- `GitProvider` → GitHub App.
- `ComputeProvider` → Hetzner Cloud.
- `AgentProvider` → pinned Codex CLI.
- `ObjectStore` → S3-compatible storage.

Provider-neutral types MUST NOT be leaky copies of provider payloads. Preserve raw provider metadata separately.

### 6.7 Logical data model

The exact normalized schema is an implementation choice, but it MUST represent these concepts without JSON blobs replacing relational authorization or state invariants:

- Identity: `users`, `github_identities`, `sessions`, and platform-admin identities.
- Tenancy: `organizations`, `organization_memberships`, `projects`, and `project_role_assignments`.
- Versioning: project/platform setting heads plus immutable revisions; an execution references an exact revision.
- Providers: Plane connections/workspaces/projects, Plane identity links, GitHub installations/repositories, and encrypted connection-secret versions.
- AI access: Codex credentials/versions, health/rate-limit observations, and refresh-generation leases/results.
- Secrets: logical secrets, immutable value versions, project grants, registry scopes, and environment-stage mappings.
- Workflow: tasks, immutable executions/input snapshots, append-only task events, parsed commands, provider references, and deterministic validation results.
- Compute: workers, server identities, boot generations, enrollment-token hashes, heartbeats, assignments, lifecycle actions, and resource/cost observations.
- Reliability: webhook deliveries, durable jobs, leases/fencing, outbox intents/attempts, and reconciliation checkpoints.
- Storage/UI: artifacts, log chunks, retention tombstones, notifications, audit events, and export requests.

Every tenant-owned row MUST carry an organization ID directly or have an unambiguous constrained parent path. Prefer direct organization IDs on high-volume/security-sensitive children so RLS and indexes do not depend on long joins. Provider external IDs are unique within their connection/installation, never assumed globally unique.

Required relational and transactional invariants include:

- One GitHub identity per GitHub numeric user ID.
- One membership per user/organization.
- At most one project role per user/project.
- At least one Owner enforced transactionally under lock.
- One active settings head while all revisions remain immutable.
- At most one enabled project per Plane connection/workspace/project tuple.
- One active Codex credential per organization.
- One task per Plane connection/work-item ID, including terminal history.
- Unique provider delivery IDs within a connection.
- Unique parsed command per source comment/delivery/version.
- Unique outbox idempotency key per intended external effect.
- Unique active worker assignment and monotonic boot generation.
- Strict artifact ownership by organization/project/task/execution.

Task current state, its append-only event, any newly scheduled job, and any outbound intent caused by the transition MUST be committed atomically. Immutable records may be corrected only by appending a superseding/correction record; do not update historical meaning in place.

Prefer declarative foreign keys, uniqueness, checks, exclusion constraints, and indexes over triggers. Cross-row rules that cannot be expressed declaratively MUST be decided in Rust and committed in a serialized transaction with the necessary row or advisory locks. Database triggers MUST NOT become a second domain model.

Use explicit lifecycle timestamps and nullable `deleted_at` only where recovery/retention requires soft deletion. Do not use soft deletion as a substitute for authorization filters. Add indexes for every foreign key and for scheduler/task/UI access paths; test query plans on the initial-scale dataset.

## 7. Suggested monorepo layout

```text
Cargo.toml
Cargo.lock
Makefile
crates/
  manager-api/
  worker-supervisor/
  domain/
  application/
  persistence-postgres/
  provider-plane/
  provider-github/
  provider-hetzner/
  object-storage-s3/
  codex-runtime/
  shared-protocol/
manager-ui/
migrations/
worker-image/
deploy/{compose,traefik}/
tests/{contract,integration,e2e}/
docs/{adr,operations}/
```

Split crates by dependency boundary for small rebuilds. Avoid a catch-all common crate and cycles. Domain MUST not depend on transport, persistence, or providers.

Use pinned stable Rust, Edition 2024, Tokio, Axum, SQLx, Serde, `tracing`, and `utoipa` or equivalent. Prefer established maintained libraries and document unusual choices in ADRs.

When implementing Svelte, the build agent MUST load the available Svelte code-writer and Svelte best-practices skills. It MUST use the shadcn skill when managing shadcn-svelte components.

## 8. Organization and project setup

### 8.1 Organization setup wizard

After a Platform Administrator creates an organization and assigns its first Owner, guide the Owner through:

1. Confirm organization/owner.
2. Connect exactly one active Codex credential type: ChatGPT account or API key.
3. Connect/select GitHub App installation(s).
4. Add Plane Cloud connection(s).
5. Select an organization-default Hetzner machine, initially a reasonable x86-64 option near 4 vCPU.
6. Confirm artifact retention.
7. Create the first project.

An organization may remain incomplete. Scheduling stays disabled and the UI explains missing requirements.

### 8.2 Project lifecycle

A project is `draft`, `enabled`, `disabled`, or `deleting`.

- `draft`: editable, cannot schedule.
- `enabled`: validated and schedulable.
- `disabled`: no new work; queued work canceled; active work continues unless explicitly canceled.
- `deleting`: immediately disabled, queued/active work canceled, metadata recoverable for 7 days before asynchronous purge.

Enabling validates Plane connection/project/webhook/mappings, GitHub installation/repository/branch/permissions, Codex health, machine selection, script syntax, and secret grants. Destructive Plane/GitHub remapping is blocked while any task is nonterminal.

One Plane connection/workspace/project tuple may belong to at most one enabled Linex Project in v1, preventing one work item from routing to competing configurations. A GitHub installation/repository may be selected by multiple Linex Projects; incoming GitHub events are routed by persisted PR/branch/task identity, never repository alone.

### 8.3 Versioned settings

Configuration changes use optimistic concurrency. Each effective project configuration is an immutable numbered revision with author/time/normalized values.

- Editing creates a revision, never overwrites one.
- A task pins the resolved revision at creation.
- Normal retries/revisions retain it.
- Restart from scratch uses the latest enabled revision.
- Old referenced revisions remain until their task/retention obligations finish.
- Defaults use explicit `inherit` or `override`; absence is not ambiguous.

### 8.4 Project settings

At minimum:

- Plane connection/project, trigger label, In Progress state, Done state.
- GitHub installation/repository and target branch.
- Workflow-file changes allowed or rejected.
- Merge method (`squash` default; optionally merge/rebase).
- Delete merged branch (enabled by default).
- Public recursive submodules (disabled by default).
- Hetzner machine inheritance/override.
- Optional Codex model/reasoning effort.
- Agent instructions, max 32 KiB UTF-8.
- Bootstrap, app start, validation, and app stop scripts/timeouts.
- Evidence policy: `auto` default, `required`, or `disabled`.
- Artifact retention: default 30, range 1–90 days.
- Project concurrency: default 1, range 1–5.
- Explicit secret grants and environment-stage mappings.

### 8.5 Deletion and recovery

- Project deletion requires typed-name confirmation by an Owner or Platform Administrator. It immediately disables scheduling, cancels queued/active work through normal cancellation, revokes project grants, and starts a 7-day recovery window. An Owner/Admin may restore during that window.
- After 7 days, an idempotent purge removes project roles, settings, tasks/executions, copied attachments, logs, evidence, provider mappings, and generated exports. Organization-level connections/credentials/secrets remain if used elsewhere. Retain only a minimal non-secret audit tombstone needed to prove deletion.
- Organization deletion is Platform-Administrator-only with typed-name confirmation and reason. It immediately suspends the tenant, invalidates cached tenant authorization, denies that organization context, cancels all work, and starts the same 7-day Admin-only recovery window. Users' global sessions remain usable for other organizations. Final purge removes all organization rows/blobs, encrypted credentials/secrets, memberships, and projects, retaining only a minimal non-identifying platform audit tombstone.
- Deleting an organization does not delete a User who belongs to another organization. Self-deleting an otherwise unassociated User revokes sessions/OAuth material and removes or pseudonymizes profile PII while retaining minimal security/audit integrity.
- Logical deletion denies all ordinary reads immediately. Physical/provider deletion is asynchronous, retryable, and visible to Platform Administrators. Backups age out under section 23 rather than being surgically edited.

## 9. Plane integration

### 9.1 Connections and webhooks

Plane Cloud is the only v1 ticket provider. An organization may configure multiple connections/workspaces; a project selects one connection/project. The v1 adapter uses the fixed `https://api.plane.so/` origin and sends the encrypted connection API key only as `X-API-Key`. Do not accept an arbitrary Plane base URL in v1. Keep the base URL inside adapter configuration so a separately reviewed self-hosted adapter can be added later. Use `/work-items/` APIs, not `/issues/`, whose support ended March 31, 2026.

Webhook setup is manual: after an Owner creates the organization Plane API connection, Linex displays a per-project opaque callback URL; an Operator creates that webhook in Plane and pastes its one-time-visible secret; Linex encrypts it and shows test/last-valid-delivery status. Operators may replace this project webhook secret but cannot view it later or retrieve/change the shared Plane API key.

Manager MUST verify the exact received body bytes using HMAC-SHA256 and constant-time comparison against `X-Plane-Signature` before deserialization, deduplicate by `X-Plane-Delivery` plus connection, validate `X-Plane-Event`, persist accepted/normalized events transactionally, return `200 OK` promptly, and perform effects asynchronously. Missing/invalid signatures return a generic non-2xx response without identifying a valid connection. Plane currently names the webhook event families `issue` and `issue_comment` even though REST uses work-item paths; isolate these provider names in the adapter. Treat create/update/delete events as duplicated and possibly out of order. A delete payload may contain only the entity ID, so normalization must tolerate absent prior fields. Retain restricted raw payloads 7 days. A five-minute incremental reconciliation repairs missed events/drift.

Plane Cloud currently limits an API key to 60 requests/minute and exposes remaining/reset headers. Implement one shared limiter per connection across Manager replicas, honor provider reset/retry information as authoritative, add jitter, and reserve a small request budget for reconciliation/critical completion updates. Do not bake 60/minute into domain logic; keep it as the adapter default because provider policy may change.

### 9.2 Eligibility and uniqueness

Trigger label defaults to `linex` and is configurable. A work item is eligible only if:

- Trigger label present.
- Not completed/canceled.
- Non-empty title and description.
- Not assigned to a human.
- No existing active or completed Linex task.
- Project/organization schedulable.

An atomic unique constraint on provider connection + Plane work-item ID creates at most one task. Canceled/failed work is retried through that task, never a duplicate. “Not assigned to a human” means the assignee set is empty or contains only a specifically configured Linex/automation identity; any unknown assignee fails eligibility.

In v1, presence of the trigger label is itself the Plane-side scheduling request; Plane project permissions govern who may apply it. Unlike comment commands, its application does not require a Plane-to-Linex identity link. Linex-originated maintenance of its status labels must never count as a new trigger event.

### 9.3 Labels, states, and human changes

Fixed labels are the configured trigger plus `linex:running`, `linex:needs-feedback`, `linex:review`, `linex:done`, and `linex:failed`.

During project setup, Linex MUST automatically attempt to create any missing fixed labels through Plane. If permissions do not allow this, setup shows exact manual instructions and the project cannot enable until all mappings validate.

On claim, asynchronously post the Linex link, move to configured In Progress, and add running. Awaiting feedback removes running/adds needs-feedback and numbered questions. PR ready removes transient labels/adds review. Successful merge removes transient labels/adds done and moves configured Done.

`linex:failed` is only for unexpected/unrecoverable failures and broken invariants—not feedback, validation with useful work, capacity/rate-limit waits, or cancellation.

Outbound effects are idempotent and origin-marked. GitHub merge is authoritative: if Plane sync fails, task stays completed with `sync_failed` while outbox retries.

- Removing trigger before start cancels queued; during active requests cancel; after PR stops more review work but leaves PR.
- Human assignment before start cancels queued; after active/PR requires explicit cancel.
- Plane Done before merge stops automation, leaves PR, and flags inconsistency.
- Edits during execution affect only later input snapshots.

### 9.4 Plane identity

Authorize comment commands by exact verified-email matching where possible; otherwise use an explicit Plane-account-to-Linex-user dashboard link. The user or Owner may create it; Owners may remove it. Links survive GitHub email changes until removed. Audit all changes. Unknown actors are ignored as unauthorized without leaking membership data.

## 10. GitHub integration

### 10.1 App and token scope

Use a public GitHub App separate from OAuth. An organization may connect multiple installations; projects select one installed repo. Restrict installations to selected repositories.

The v1 App manifest SHOULD request these repository permissions, reduced further if endpoint contract tests prove one unnecessary:

- Metadata: read (implicit).
- Contents: write, for Git-over-HTTPS and branch content.
- Pull requests: write, for PR creation/update/review metadata/merge.
- Issues: write, for PR conversation comments where the API requires it.
- Checks: read.
- Commit statuses: read.
- Actions: read, for workflow/check diagnostics.
- Workflows: write, needed only by projects allowed to change `.github/workflows/**`.

Subscribe to `installation`, `installation_repositories`, `push`, `pull_request`, `pull_request_review`, `pull_request_review_comment`, `issue_comment`, `check_run`, `check_suite`, `status`, and `workflow_run` events as supported by the granted permissions. Document and contract-test the exact manifest.

Each installation token MUST be restricted to the one project repository and the smallest permission subset for that operation. Omit Workflows from tokens when workflow edits are disabled. Never persist an installation token or expose it to Codex.

For every GitHub App webhook, verify the exact raw body with HMAC-SHA256 against `X-Hub-Signature-256` using constant-time comparison before parsing; deduplicate by `X-GitHub-Delivery`; validate event type, installation ID, repository numeric ID, and App installation ownership. Use JSON webhook content type. Installation removal/repository-removal events immediately make affected projects invalid for new work and visibly pause them.

Track GitHub primary and secondary rate-limit responses per installation, honor reset/`Retry-After`, use conditional requests where useful, and coordinate retries through PostgreSQL so replicas do not stampede. Merge/completion reconciliation has priority over cosmetic comments; rate limiting pauses only operations that cannot safely proceed without GitHub truth.

### 10.2 Branches and commits

- Target branch configurable, default repository default.
- Branch `linex/<plane-id>-<short-title>`, normalized/collision-safe.
- Retry/revision retains branch/PR; restart creates new branch and closes old PR with explanation, retaining its branch until cleanup.
- Codex creates local commits using a deterministic GitHub App bot name/noreply identity resolved and documented during App setup; preserve them, default squash merge. Do not use a human user's OAuth identity.
- No force pushes. Reject unrelated roots, rewritten prior history, and unexpected target changes.
- No signed commits; flag incompatible branch rules.
- Full-history clones, configurable timeout, Git LFS supported.
- Public submodules only when enabled; reject private ones.
- Humans may push to the Linex branch; later execution preserves/incorporates their commits.

An authorized retry after an unmerged PR was closed attempts to reopen that PR when GitHub allows it and its branch/head are intact; otherwise it creates a new PR for the same branch and links both records. If the branch or expected commit ancestry no longer exists, ordinary retry is refused with a restart-from-scratch action. A merged PR/task is never retryable.

Supervisor verifies clean tree, ancestry, expected base/head, workflow-path policy, submodule/symlink/history policy, and authorship. Codex gets one chance to commit useful uncommitted work. Trusted Supervisor pushes without putting credentials in agent-visible args/config/files; Manager verifies exact remote SHA through GitHub.

Supervisor performs the initial clone/fetch, Git LFS materialization, and enabled submodule initialization while its short-lived token is available, then removes credential helpers/extra headers and normalizes the remote before handing ownership to the agent. If later work requires another private fetch, Codex requests a narrow Supervisor fetch operation; it never receives the token. Public submodules may be fetched directly.

### 10.3 Pull requests and evidence links

PR body includes Plane link/ID, summary/behavior, validation results, limitations/manual actions, safe secret setup instructions, Linex task link, and private authenticated evidence links.

Mark ready only when deterministic validation passes and no material uncertainty remains. Keep draft for failed validation with useful work, required feedback, missing required evidence, or agent uncertainty. Optional evidence failure is only a warning.

When feedback is required and a PR already exists, keep it draft and post/link the same numbered request in both the PR conversation and Plane. Either authorized channel may answer; the next execution snapshots both and avoids asking an already answered question again.

### 10.4 Commands, review, and merge

- `/linex`: continue/reassess from latest authoritative conversation.
- `/linex <instruction>`: steer implementation.
- `/linex cancel`, `/linex retry`, `/linex restart`, `/linex merge`.

A command starts a non-quoted line. Ignore code blocks, quotes, edits that removed it, bots, and Linex comments. Deduplicate deliveries. Reject ambiguous comments with multiple commands. UI buttons use identical application commands.

GitHub command/review authorization resolves the webhook `sender.id` to the same GitHub numeric identity used for Linex login, then evaluates current organization/project role. Never authorize by mutable login name, commit author email, or claimed text. Bind `/linex merge` to the observed PR head SHA; it becomes stale when head changes.

Plane is primary before PR/ready; GitHub primary afterward, but authorized Plane commands remain valid. Schedule revision only for `changes_requested` reviews or authorized `/linex`; ordinary comments/bots do not. Reopened PR requires a new command.

A `changes_requested` review starts paid work only when its human author has repository permission that GitHub reports as eligible for review/branch-protection purposes. The reviewer does not also need a Linex account. Free-form slash commands always require a linked Linex account with Developer-or-higher project authority.

Merge requires one current human approval for current head SHA, satisfied GitHub protections/checks, and authorized `/linex merge`. Owner/Operator/Developer may command it. Recheck immediately before configured merge. Direct human merge also completes workflow.

Failed required checks get at most one automatic Codex repair per failure episode, then feedback. A human push resets it. Pending checks reconcile every five minutes and wait indefinitely. PR close without merge is canceled/retryable, not failed.

A Developer “start” action does not create a task detached from Plane and cannot bypass eligibility. It means resume/continue an existing eligible task from a state that permits a new execution; the dashboard action is equivalent to an authorized bare `/linex` command. New tasks originate only from the configured Plane trigger in v1.

## 11. Task and execution model

### 11.1 Task state machine

Task stores current state for efficient queries and an append-only event timeline for audit/reconstruction. V1 is not full event sourcing.

```text
queued
  -> provisioning
  -> assessing
     -> awaiting_feedback
     -> implementing
        -> validating
           -> awaiting_feedback
           -> awaiting_review

awaiting_feedback | awaiting_review
  -> revision_queued
  -> provisioning

awaiting_review
  -> merge_queued
  -> merging
  -> completed

any nonterminal active state
  -> canceling
  -> canceled

unexpected unrecoverable condition
  -> failed
```

`paused` is a schedulability condition layered on the lifecycle state, with a structured reason such as `platform_maintenance`, `organization_suspended`, `project_disabled`, `credential_rate_limited` (with reset), `credential_unhealthy`, `secret_unavailable`, `waiting_for_capacity`, concurrency limit, or provider outage.

Represent this as two fields: authoritative `lifecycle_state` and `scheduling_status` (`eligible`, `paused`, or `not_applicable`) plus nullable typed pause reason/details. The UI may display “paused” as the primary status, but resumption returns to the preserved lifecycle state. Do not encode every pause reason as a new lifecycle state.

At most one nonterminal Execution may belong to a Task. `completed` can never be reopened. `canceled` and `failed` have no running work but may transition to `revision_queued` only through an authorized retry/restart after current eligibility/configuration is revalidated; starting that recovery removes stale failed/transient Plane labels through the outbox. `awaiting_feedback` and `awaiting_review` are nonterminal and hold no worker.

Transitions MUST be enumerated and unit tested. Every transition records actor/origin, prior/new state, reason code, correlated delivery/job, and time in the same transaction as current state and any outbox intent. Invalid transitions fail hard, fence further effects, and require a fresh retry through a predefined transition.

The task owns durable intent; the execution owns one attempt. Worker/job status MUST NOT be copied directly into task state. A transition handler locks the task row, verifies its revision and execution fencing token, then commits one state/event/outbox transaction. Stale webhooks, jobs, workers, and UI commands become recorded no-ops or `409 Conflict`, never retrograde transitions.

State completion guards:

- `provisioning -> assessing` only after a matching-generation worker passes self-check and trusted checkout completes.
- `assessing -> implementing` only after a clean-tree readiness result says ready.
- `implementing -> validating` only after Codex exits and its structured result/filesystem snapshot are sealed against further writes.
- Remain logically `validating` while trusted checks, push, and PR publication are pending; UI may show a derived “publishing” phase. Enter `awaiting_review` only after GitHub confirms the expected branch SHA and PR.
- End the execution and clean/rebuild the worker after inputs/results needed for a later execution are durable; `awaiting_feedback`/`awaiting_review` never keep a worker.
- `merge_queued -> merging` only after current approval/head/check authorization is reverified. Conflict sends the task through a new conflict-repair execution; successful GitHub merge alone permits `completed` even while Plane sync is pending.
- A failed/canceled execution cannot report late success because its fencing token is invalidated before replacement/cancellation commits.

### 11.2 Immutable executions and inputs

Every attempt creates an Execution logical aggregate whose durable historical meaning is immutable. Its definition is inserted once before work begins and contains the facts known at creation: organization/project/task, attempt number and type, initiating command/origin, immutable input-snapshot reference, settings revision, requested CLI/model/reasoning values, credential-version reference, and creation time. Runtime application code MUST NOT update this definition. Attempt type records why the execution began rather than restricting the phases it may traverse: an initial `readiness` execution may continue through implementation on the same worker after the verified-ready gate; if it ends for feedback, an authorized continuation creates a new `implementation` execution.

Across its immutable definition, append-only lifecycle/assignment/stage-result records, and insert-once terminal result, the Execution aggregate contains:

- Attempt number/type: readiness, implementation, revision, retry, restart, check repair, or conflict repair.
- State/outcome/reason and start/end times.
- Worker/server/boot generation.
- Immutable input snapshot references.
- Base, initial branch, local final, pushed, and observed remote SHAs.
- Settings revision.
- Requested/resolved Codex CLI, model, reasoning effort, and credential version.
- Script/validation exit records.
- Structured Codex result.
- Log/evidence references and retention deadlines.

Fields learned after creation MUST NOT be written back into the immutable definition. Record lifecycle facts, intermediate readiness/implementation/validation results, and worker assignment epochs append-only. Record the terminal outcome/result exactly once. A small mutable runtime projection MAY store the current phase, assignment epoch, revision, deadlines, and convenience timestamps for scheduling and queries, but it MUST be reconstructable from durable facts, MUST NOT be the sole audit authority, and may change only through typed transitions guarded by compare-and-swap revision and the current fencing token. Corrections append a reasoned superseding record rather than modifying original meaning. Authorized retention purge may delete due scoped records under section 8.5/16; it may not rewrite them first. The binding persistence contract is recorded in `docs/adr/0001-execution-persistence.md`.

The immutable input snapshot includes current Plane title/description/comments/attachments; relevant GitHub PR, diff, reviews, comments, and checks; repo/base/branch SHAs; prior execution summaries and deterministic results; and settings revision.

Every execution starts a fresh Codex session reconstructed from authoritative data. Hidden agent thread state is never authoritative.

### 11.3 Retry and cancellation

- `retry` creates a new execution on existing branch/PR.
- `restart` creates a new execution using current settings and a fresh branch, preserving task timeline and superseded PR linkage.
- Cancel stops Codex, revokes temporary credentials, preserves logs/branch/PR, destroys or safely rebuilds worker, marks execution canceled, and leaves task retryable.
- Provisioning/network/bootstrap-infrastructure failures: at most 2 automatic retries with backoff.
- Codex process/provider failure: at most 1 automatic retry.
- Validation failure, agent blocker, and cancellation: no automatic retry, apart from the separate one-time GitHub-check repair.
- A retry is always a new record/process, never mutation/resumption of an execution.

Default timeouts:

- Provision 10 minutes; worker bootstrap/clone 20 minutes; Codex 2 hours; graceful cancel 30 seconds.
- Project bootstrap 20 minutes; app start 10 minutes; validation 30 minutes; app stop 5 minutes.
- No overall task deadline.

Project script timeouts are configurable within platform bounds. Preserve available diagnostics on timeout.

## 12. Readiness, implementation, and verification

### 12.1 Mandatory readiness pass

Every new task starts with a read-only Codex readiness pass. It may inspect checkout but MUST NOT modify it. Assess whether the request is clear/bounded, relevant code exists, acceptance criteria are usable, local workflow is viable, required credentials/infrastructure are supported, and material questions remain.

Supervisor presents the assessment checkout read-only to `linex-agent` using ownership/mount permissions, with a separate writable temporary directory, then records/verifies unchanged HEAD, index, worktree, untracked-file set, and submodule state. Verification is still required as defense in depth. Any writes are discarded and never carried into implementation. If the plan says ready but the tree changed, restore from trusted checkout (or reclone if uncertain), record the policy violation, then continue only with a clean writable implementation checkout.

Produce a structured plan with understanding, affected areas, approach, validation, risks, and numbered questions. Post it to Plane through the outbox.

- Ready: continue automatically in the same worker; comment delivery need not block progress.
- Clarification needed: `awaiting_feedback`, post questions, update labels, destroy worker.
- Authorized follow-up `/linex ...`: begin implementation using answer/prior plan; no second readiness-only pass is required in v1.

### 12.2 Project scripts

Optional multiline Bash settings run from repo root with strict behavior equivalent to `set -euo pipefail`:

1. `bootstrap_script`: once per fresh execution after clone, before Codex; dependencies/migrations/seeding.
2. `app_start_script`: normally Docker Compose.
3. `validation_script`: deterministic format/lint/test/build checks.
4. `app_stop_script`: best-effort cleanup.

The repo is expected to run locally using Docker Compose. Codex may create/repair Compose. Services may communicate/reach allowed public endpoints, but ports bind only to loopback/private test networks.

Scripts run non-interactively as `linex-agent`, receive only the environment values explicitly granted to that stage, and stream tagged stdout/stderr. Exit code 0 is success; any other code or timeout is failure. `app_start_script` must return after starting the application (for example `docker compose up -d`); a forever-running foreground server is killed at the start timeout. `app_stop_script` runs after a successful start on normal completion, validation failure, and cancellation, but its failure cannot prevent forced container/process cleanup.

A bootstrap failure is shown to Codex once for repository-owned repair. Validation may iterate until deadline. Useful safe work that still fails becomes a draft PR plus feedback, not automatically `failed`.

### 12.3 Agent context and capabilities

Instruction precedence:

1. Immutable Linex safety and result-contract instructions.
2. Project agent instructions.
3. Repository `AGENTS.md` instructions in normal scope.
4. Authoritative task context and human steering.

Allow built-in Codex capabilities and configure Playwright MCP by default and without a v1 disable switch. Prohibit other external MCP servers, plugins, and user-installed skills. Enable Codex web search when supported and capture materially used source URLs.

Download Plane attachments/images into an isolated read-only input area, max 20 and 100 MiB total/execution. Treat names/content as untrusted; prevent path traversal and accidental execution.

Codex returns bounded structured output: `status`, `summary`, `tests_run`, `evidence_paths`, `blockers`, explicit uncertainty, `suggested_pr_body`, and research source URLs. Malformed output does not erase work; record protocol failure and independently inspect recoverable state.

### 12.4 Independent verification

After Codex exits, Supervisor/Manager MUST:

1. Run configured validation regardless of Codex's claim.
2. Validate working tree, commits, ancestry, and policy paths.
3. Scan added/modified blobs for known execution credentials and high-confidence credential patterns before any push; a match blocks publication and produces safe feedback/diagnostics without echoing the value.
4. Validate evidence.
5. Check durable GitHub credentials did not enter known agent-visible configuration/output.
6. Push through trusted Supervisor.
7. Query GitHub for exact branch SHA/PR state.
8. Decide ready/draft/feedback from deterministic results plus explicit uncertainty.

If no validation script exists, display `validation not configured`; never imply pass. Merge-conflict resolution may use Codex in a new execution, followed by all normal verification/approval rules.

## 13. Codex credentials and runtime

### 13.1 Credential types and health

Each organization selects exactly one active type: ChatGPT/Codex subscription login or OpenAI API key. Owners connect/replace/test/remove. Operators see type, plan, health, last successful use, masked metadata, and reported rate-limit utilization, never plaintext.

ChatGPT login uses an isolated temporary supported Codex app-server/auth environment; UI displays the official device URL/code. On completion Manager validates identity/plan metadata, encrypts the credential bundle, and destroys plaintext temporary files.

Persist a credential-connection attempt with Owner, organization, expiry, state, and a single-replica lease. Only that replica owns the temporary auth process. UI may reconnect/poll any replica for durable attempt state. If the owner replica dies, expires, or loses its lease before encrypted credential commit, mark `restart_required`, destroy recoverable temporary material, and require a new device flow; never guess that login succeeded. One successful compare-and-swap may activate the resulting credential.

API key input is one-time over TLS, tested safely before activation when possible, encrypted, and later represented by type/last four only.

When Codex reports a usage limit, pause queued work until reset and resume automatically.

For an execution, Manager decrypts only the pinned credential version and sends it over the authenticated worker channel after assignment. Supervisor materializes it just in time in an execution-only `CODEX_HOME` owned `0700` by `linex-agent`, preferably on tmpfs, and removes it after Codex exits before any server reuse. It MUST NOT appear in the generated prompt, repository, logs, environment dumps, diagnostics, or artifact uploads. This directory is necessarily readable by Codex/repository processes running as the agent user; the organization warning must accurately describe that residual risk.

### 13.2 Concurrent use and refresh

Multiple executions may use one credential concurrently. Subscription refresh uses generation/CAS:

1. Checkout generation N.
2. Validate/store returned refresh only if N is current.
3. Discard a losing refresh.
4. A now-unauthenticated process may restart once using newest generation.
5. Repeated conflicts/auth failures mark unhealthy and pause new work.

If saving refreshed auth fails after a PR/result was independently verified, preserve work but mark credential unhealthy.

### 13.3 CLI, model, and reasoning

- Admin pins one Codex CLI version platform-wide; activation is immediate without canary after the owner tests locally.
- Check daily for a newer release and notify Platform Administrators only; never auto-upgrade.
- Model/reasoning are optional project settings; unset uses CLI/model defaults.
- Validate effort against discovered capabilities when possible.
- Discovery failure uses CLI default with warning.
- Configured model unavailable at execution time automatically falls back to pinned CLI default; prominently record and notify.
- Record requested and resolved values per execution.

Use supported noninteractive structured-output mode for work and supported app-server behavior for auth. Do not couple domain logic to undocumented internal protocols.

## 14. Worker compute, scheduling, and lifecycle

### 14.1 Hetzner and machine settings

Hetzner Cloud is v1 compute; its token is platform-owned. Defaults: x86-64, `hel1`, Ubuntu 24.04 LTS or reproducible Linex image, primary IPv4. Keep architecture/location/image/server-type in adapter/config records, not core enums.

Admins maintain server-type/image allowlists. Organization setup requires a default machine around 4 vCPU; projects explicitly inherit/override; tickets cannot override.

Machine UI shows current provider resource details, indicative price, and live-ish location availability. Recheck immediately before provision; availability is not a guarantee. Brief in-process request coalescing is enough. If unavailable, enter `waiting_for_capacity`, exponential backoff, and after 2 hours pause for manual action. Never silently substitute a different/more expensive type.

### 14.2 Scheduling

- Global concurrent executions: admin-configurable, default 10.
- Project concurrency: default 1, range 1–5.
- Credential/provider constraints further limit work.

Fair order: round-robin organizations; within org Plane priority urgent/high/medium/low-or-none; then oldest enqueue; small bounded revision/retry boost without starvation. Prefer compatible same-org paid worker, waiting at most one minute when capacity otherwise exists.

Admin maintenance mode stops claims/provisioning and shows banner. Active work finishes by default; explicit admin action may cancel it.

### 14.3 Isolation

- Root `linex-supervisor` owns trust boundary; unprivileged `linex-agent` owns repo/runs Codex.
- Rootless Docker for Compose/build/test; no sudo, host Docker socket, supervisor files, or broad trusted IPC.
- Reserve approximately 1 GiB RAM, 10% CPU, 5 GiB disk for OS/Supervisor; configurable.
- Bound processes, descriptors, disk, memory, CPU so cleanup/heartbeats survive agent load.

Allow public internet but enforce host-level `nftables`/equivalent policy for both host processes and rootless-container traffic. Block cloud metadata/link-local (including `169.254.169.254`), loopback destinations outside the local namespace, RFC1918/private except the exact authenticated Manager destination and worker-local test networks, SMTP ports, and unsolicited inbound/public application ports. Apply equivalent IPv6 rules or disable non-required IPv6 so it cannot bypass policy. Later previews may use an explicit authenticated tunnel broker; none in v1.

No public SSH; admins use Hetzner emergency console. Quarantine isolates at most one hour, then deletes.

### 14.4 Enrollment and connection

Initial/rebuild cloud-init holds bootstrap material and a random 256-bit, 15-minute, single-use enrollment token. Store only its hash in PostgreSQL. Bind enrollment to expected Hetzner server ID, source network expectation, and boot generation; reject replay/wrong/expired/unexpected attempts. The Supervisor generates its local key/nonce and exchanges the token over TLS. Successful enrollment returns a random opaque root-only generation identity scoped to worker/server/boot generation and protocol version, valid at most 30 minutes and renewed/rotated after at most 15 minutes. Store only a verifier hash where recovery is unnecessary. This identity authorizes connection, heartbeat, self-check, renewal, command acknowledgement, and safe lifecycle diagnostics; while unassigned it MUST NOT authorize tenant/task inputs, tenant credentials, Git/OCI brokers, results, logs, evidence, artifacts, or other execution data. Manager can fence the generation immediately; never accept an old generation after reassignment. Reject incompatible protocol versions before command delivery.

In the same database transaction that establishes an active assignment epoch and advances its monotonic fence, Manager issues a separate random opaque execution capability valid at most 15 minutes. Bind it to organization/project/task/execution, worker/server/boot generation, assignment epoch/fence, protocol version, allowed operation audiences, and expiry; store only its verifier hash. It may rotate only while every binding remains current and authorized. Execution data endpoints MUST validate both the current generation identity and this capability against the authoritative database assignment; an execution ID alone is never authority. Completion, cancellation, project/organization suspension, worker loss, assignment replacement, quarantine, rebuild, or generation fencing stops renewal and makes every older capability/result/upload invalid before local cleanup is trusted.

Supervisor stores both credentials outside agent-readable paths with mode `0600`, sends them only in TLS authorization headers, and never includes them in child environments, arguments, logs, repository files, or broad IPC. The assignment envelope sent over the generation-authenticated channel contains only the execution capability and minimum routing metadata; source content and secrets are fetched only afterward through execution-authorized operations. The 256-bit enrollment token itself is the initial possession proof; source IP/server ID checks are defense in depth, not standalone authentication. The binding protocol decision is recorded in `docs/adr/0002-worker-identity-and-execution-capabilities.md`.

Cloud-init MUST avoid echoing the token, complete enrollment before starting any agent-controlled process, then remove/permission-restrict cached user-data and bootstrap logs that contain it. Host firewall blocks later metadata-service access. The used token remains invalid even if recovered.

Worker opens authenticated outbound WebSocket to any Manager for commands, heartbeats, and small events; HTTPS handles bulk logs/evidence.

- Heartbeat 10s; disconnected 30s; lost 2m.
- Lost worker is fenced, deleted, and retried per policy.
- Buffer max 100 MiB compressed logs during Manager outage; exponential reconnect; do not continue agent work >2m without control-plane contact.
- Commands are durable DB rows. Socket-owning replica only forwards; every command/result is uniquely identified/idempotently acknowledged.

### 14.5 Reuse/deletion and billing boundary

No permanently warm workers.

- Worker lifecycle is explicit: `requested -> creating -> bootstrapping -> ready -> assigned -> draining -> rebuilding -> ready`, or from any applicable state to `quarantined -> deleting -> deleted`. `lost` fences identity/work and proceeds to deletion. State changes and provider action IDs are persisted; reconciliation, not an in-memory waiter, completes them.
- An occupied worker may be reimaged/reused only for the same organization. V1 MUST call Hetzner's server rebuild action with an official/golden clean image **and fresh `user_data`**, which Hetzner supports independently of server creation. Fresh user data contains a new single-use enrollment token and boot generation.
- Before rebuild, revoke the old worker identity, stop accepting results/uploads, terminate the execution, and detach/delete any Linex-created volumes. After rebuild, accept the server only when the new generation enrolls and reports the expected clean image/Supervisor/protocol versions. Do not trust agent-run deletion as proof of cleanliness.
- Any unverifiable cleanup means delete.
- Never reassign an occupied server across organizations; cross-org requires deletion/new server.
- Never snapshot occupied workers. Prefer reproducible clean image, official Ubuntu/cloud-init fallback.
- A never-occupied clean server may be globally assigned. Its first assignment transaction MUST bind the server and current generation metadata permanently to that organization before issuing the execution capability. A rebuilt ready server retains that organization affinity. Affinity alone never grants the generation identity access to tenant data.

Use original server creation/billing metadata; a rebuild does not reset Linex's calculated boundary. Hetzner rounds partial server usage up to full hours and bills powered-off servers while they exist. Reuse compatible work when beneficial, but delete idle 15 minutes before the next hourly boundary. If it becomes idle inside the final 15 minutes, delete immediately unless compatible queued work is ready. Never cross a boundary just to stay warm.

After an execution, choose the next durable action before cleanup: if deletion is already indicated by cutoff/failure/maintenance, delete directly and do not waste time rebuilding; otherwise rebuild immediately so any idle server is already clean before it can be assigned again.

Create a Primary IPv4 with the server using auto-delete and keep it through same-server rebuilds. Primary IPv4 is separately billable while it exists, including when unassigned. After server deletion, reconciliation confirms both server and intended auto-created IPv4 are gone and deletes an orphan explicitly if needed. Do not hardcode current prices; store the price observation/currency/time used for UI estimates.

### 14.6 Worker image and bootstrap

`worker-image/` MUST reproducibly build/document a clean Ubuntu-derived image containing the trusted Supervisor, rootless-Docker prerequisites, network/resource policy, and only generally required runtimes. Record image build source revision and immutable provider image ID. Never build from a task worker.

Cloud-init/rebuild user data is rendered from a small versioned template containing Manager public endpoint, expected versions, enrollment token/generation, and no tenant/provider credentials. Create servers without injected human SSH keys and block inbound SSH in the Hetzner firewall; emergency Console access remains provider-side.

Install the selected pinned Codex CLI into a root-owned versioned path, verify registry/package integrity available to the package manager, and invoke that exact path. Never run an unpinned “latest” install on each task. A CLI version change may run a trusted bootstrap install or require a new image, but must not allow repository code to alter the executable used by Supervisor.

Before reporting ready, Supervisor self-checks OS/image version, protocol, expected CLI, rootless Docker/Compose, disk/resources, egress policy, time synchronization, and writable/forbidden paths. Failed self-check causes deletion or clean rebuild, never task execution.

## 15. Secret management

### 15.1 Platform secrets and encryption

Hetzner token, GitHub App key/OAuth secret, DB/S3 credentials, session/encryption keys are deployment secrets. Initially load service-specific values from deployment `.env` via Compose and commit only `.env.example`. Never put platform secrets in tenant secret tables/workers. Prefer mounting master encryption key as file/Docker secret; recommend external secret facility for mature production.

Use authenticated application encryption (XChaCha20-Poly1305 or AES-256-GCM): random nonce/value, associated data binding tenant/record/type/key version, stored algorithm/key metadata, short-lived/zeroized plaintext where practical, immutable replacement versions, optimistic updates, metadata-only audits. Back up key separately from data.

Configuration supplies one active encryption key version and any still-required previous versions. New writes use active key; an Admin-only background rotation re-encrypts rows with compare-and-swap and can resume safely. Startup/readiness MUST fail if any referenced key version is unavailable. Remove an old key only after a database verification proves no live ciphertext references it and backups containing it have aged out or retain separately controlled recovery material.

### 15.2 OCI registry broker

OCI credentials are the only brokered type; design interface for later npm/Python/Cargo/HTTP brokers.

- Owners manage/test values; Developers may see names/metadata, never values.
- Operators attach via explicit project grants.
- Grant exact public registry hostname + namespace prefixes; no wildcard hosts/private networks.
- Recommend read-only scopes and warn otherwise.
- Test on create/update or Owner button, not periodically.

Supervisor receives credential, makes root-only temporary Docker auth, validates image against grant, pulls to rootless runtime, deletes auth, and audits. Codex may request narrow pull/use image but never receives password. Pre-pull Compose images where feasible.

### 15.3 Agent-accessible environment values

V1 permits arbitrary string values as env vars, deliberately less safe.

- Owners control values; Operators map granted versions to env names/stages.
- Stages independently selectable: bootstrap, Codex, app start, validation, app stop; default none.
- Each selection prominently warns repository code/Codex can read/exfiltrate it.
- Strings only; conservative POSIX env names; no secret files.
- Direct process environment, never project `.env`, prompts, API returns, args, audits, or object names.
- Redact known values and common encodings where practical as `[REDACTED: <name>]`; state this is not guaranteed.

Versions are immutable. On revocation: queued pauses `secret_unavailable`; not-yet-started stage refuses; process already given value may finish. Unsupported secret needs become feedback with user setup instructions.

## 16. Logs, attachments, evidence, retention

Logs are separate sources (system/supervisor, bootstrap/clone, Codex, app, validation) and ordered compressed chunks. Per-execution cap 500 MiB; on truncation preserve structured result, final tails, markers, fatal diagnostics. Developer+ only may view/download logs.

Evidence accepts PNG/JPEG/WebP, max 30 files, 10 MiB each, and 300 MiB total/execution. Validate actual type/size, regular file, contained resolved path, no symlink. Use exact execution-scoped uploads. Keep private, linked through authenticated Linex UI with thumbnails/full viewer/metadata.

Evidence modes: disabled; auto (failure warning); required (absence keeps draft/feedback, not failed).

In `auto`/`required`, when the changed behavior has a browser-visible surface and the app starts successfully, instruct Codex to use Playwright to exercise the relevant path and capture before/after or final-state screenshots as appropriate. Do not require screenshots for backend-only work where they would be meaningless. Evidence metadata records the producing execution, relative source path/test step, capture time, dimensions/type/hash, and whether Manager verified only the file or also an associated deterministic browser assertion.

Retention:

- Metadata/audit indefinite until the explicit project, organization, or user deletion policy applies.
- Logs/evidence/copied attachments project-configurable 1–90 days, default 30.
- Raw webhooks 7 days; exports 24 hours.
- Project/organization deletion and recovery follow section 8.5.
- Owner/Admin manual purge.

Mark-and-sweep deletion is acceptable. Deny access immediately after logical delete; retry object/provider failures and surface to admins.

## 17. Durable jobs, outbox, and reconciliation

Jobs store versioned payload, tenant, priority, available time, attempts, lease owner/expiry, fencing token, idempotency key, last error, terminal disposition. Claim transactionally, renew bounded leases, reject stale results, retry transient errors with jitter, dead-letter visibly, and never hold DB transactions across provider calls.

Rust application services own claim eligibility, retry classification, transition legality, and effect scheduling. The PostgreSQL adapter may express atomic claims and fenced compare-and-swap changes as parameterized SQL, but no stored procedure or trigger may own those decisions.

Lease, timeout, ordering, and retention decisions use PostgreSQL/server-observed UTC time, not worker/browser clocks. Worker timestamps are retained as diagnostics but normalized ingestion time is authoritative.

Every external side effect gets an outbox row in same transaction as domain event. Delivery is at least once; use provider idempotency where possible and Linex effect keys always; record provider result identity; duplicate success is success. Admin retry/discard requires reason/audit. UI distinguishes authoritative state from `sync_pending`/`sync_failed`.

Reconcile Plane and GitHub every five minutes while relevant, plus Hetzner servers/IPs, expired leases/workers/uploads, retention tombstones, and credential reset times. Loops are incremental/cursor-based, rate-limit aware, and multi-replica safe.

## 18. API and live updates

- REST `/api/v1`; generated deterministic OpenAPI; generated TS client with CI drift check.
- Cursor pagination; stable safe error codes/messages/request IDs.
- `Idempotency-Key` for applicable mutations.
- Explicit DTOs, strict body/field/upload/page limits; never serialize DB/ciphertext records.
- SSE for task/timeline/log/notification updates, authorized at connect and membership changes, `Last-Event-ID` replay, heartbeats/backpressure/resync, no sticky sessions.
- Separately versioned authenticated worker enrollment/WS/heartbeat/command/result/log/artifact endpoints with scoped expiry/replay limits.
- Webhooks use raw signature verification, dedupe, size/content limits, rate limiting, safe logs, fast durable acknowledgement; never trust tenant IDs in payload fields.

The OpenAPI surface SHOULD be organized around these route families rather than provider-shaped RPC endpoints:

```text
/api/v1/auth/*
/api/v1/me/*
/api/v1/organizations/*
/api/v1/organizations/{organization_id}/members/*
/api/v1/organizations/{organization_id}/connections/*
/api/v1/organizations/{organization_id}/credentials/*
/api/v1/organizations/{organization_id}/secrets/*
/api/v1/projects/*
/api/v1/projects/{project_id}/settings/*
/api/v1/projects/{project_id}/roles/*
/api/v1/tasks/*
/api/v1/tasks/{task_id}/commands/*
/api/v1/tasks/{task_id}/events
/api/v1/tasks/{task_id}/executions/*
/api/v1/artifacts/*
/api/v1/notifications/*
/api/v1/audit-events
/api/v1/exports/*
/api/v1/admin/*
/webhooks/plane/{opaque_connection_key}
/webhooks/github
/worker/v1/*
```

Do not encode authorization by allowing arbitrary organization IDs alone; resolve an explicit active organization context and verify access to each resource. Command endpoints accept expected task revision/state so stale UI actions return a conflict with refreshed allowed actions.

HTTP conventions:

- `200/201` for completed reads/creates, `202` plus operation ID for durable asynchronous work, `204` only when no response state is useful.
- `400` malformed protocol, `401` no/invalid session, `403` known but unauthorized, `404` for resources whose existence must not leak, `409` domain state/idempotency conflict, `412` optimistic revision mismatch, `422` well-formed validation failure, `429` rate limit with retry metadata.
- Mutable resource responses include a numeric revision and ETag. `PATCH`/`DELETE` require `If-Match`; never use last-write-wins.
- Async operation resources expose state, safe error code, timestamps, and resulting resource link. UI polls or observes SSE; HTTP requests do not remain open for provider/worker completion.
- List cursors are opaque, signed or server-validated, stable for the documented sort, and bounded to a maximum page size of 100 (default 25).
- Dates use RFC 3339 UTC, enums are documented strings, and unknown response fields must be tolerated by clients.

Initial stable error taxonomy includes `authentication_required`, `forbidden`, `tenant_context_required`, `not_found`, `revision_conflict`, `invalid_transition`, `project_not_ready`, `provider_permission_missing`, `provider_rate_limited`, `credential_unhealthy`, `secret_unavailable`, `capacity_unavailable`, `worker_lost`, `execution_timeout`, `validation_failed`, `policy_violation`, and `sync_failed`. Add codes compatibly; never repurpose an existing code.

## 19. Manager UI

### 19.1 Global requirements

Responsive mobile/tablet/desktop; light/dark; English; strings localization-ready. WCAG 2.2 AA is release-blocking and AAA preferred where practical. Support keyboard, visible focus, semantics, contrast, reduced motion, and accessible live announcements. Confirm destructive operations and explain cancellation/retention. Never render raw provider/agent HTML or reveal submitted secrets.

Users belonging to multiple organizations get an always-visible organization switcher. Organization context appears in URL/navigation and every API call is re-authorized; switching cannot retain another tenant's cached rows, live streams, filters containing private values, or artifact URLs. Platform Administrators entering a tenant context see a persistent admin-access banner.

Primary screens:

1. Organization dashboard.
2. Project list/setup/settings.
3. Task list.
4. Task detail.
5. Members/project roles.
6. Integrations/credential health.
7. Secrets/grants.
8. Audit/export.
9. Admin dashboard.
10. Admin organizations/users.
11. Admin workers/scheduling.
12. Admin infrastructure/settings/outbox failures.

Dashboard cards: task-state counts, workers/concurrency, recent activity, integration/credential warnings, estimated worker hours/cost clearly marked non-billing.

Task table: search, project/status/author filters, Plane-priority/age sort, cursor pages, shareable query params. Detail: current reason/actions/links/sync, immutable combined Manager/Plane/GitHub/worker/user timeline, executions/settings/inputs, PR/commits/validation/checks, feedback, logs, evidence.

Terminal log viewer: combined default + source tabs/filters, pause/follow-tail/search/wrap/timestamps/download. Evidence gallery: thumbnails/full view/execution/source/download.

Integration UI shows scope, health, last result, setup/test. Codex also shows plan/identity/rate utilization/reset. Secret UI shows only name/type/scope/grants/version/health/times and repeats agent-exfiltration warnings on new grants.

In-app notifications only: feedback, PR/review, merge, failure/cancel, connection/credential, membership. Retain 90 days and reauthorize target on open.

Users see stable safe errors/request ID; stack traces/platform crash detail admin-only.

## 20. Audit and export

Append-only audit fields: actor type/ID, effective org/project, action, target, safe before/after metadata, IP/user-agent when appropriate, correlation ID, UTC.

Audit login/session/security events; org/member/roles; project/revisions; connections/credentials; secret metadata/grants/use; commands/transitions/retries/cancel/restart/merge; admin access/maintenance/worker/outbox actions; exports/purges. Never audit plaintext credentials/tokens or unnecessary source/log content.

Owners/Admins can request async organization ZIP export with JSON/CSV metadata, settings history, audit, task/execution summaries, eligible retained artifacts. Exclude repos, secret values/ciphertext, platform data. Authenticated link expires 24h; request/download audited.

## 21. Deployment and configuration

### 21.1 Local development

Docker Compose MUST provide a one-command stack with hot-reloading Manager where practical, Manager UI dev server/HMR, PostgreSQL, `Manager-MinIO` plus bucket initialization, and provider fakes for tests.

Traefik is optional in default development so UI/API hot reload stay direct. Provide an optional proxy profile for production-routing parity.

Developers may explicitly connect local Manager to real production Plane/GitHub/Hetzner/OpenAI/S3 credentials. Fakes remain test defaults; no fake-provider UI debug panel is needed.

Provide `.env.example`, startup validation, clear missing-variable errors, safe seeded data where useful, and reset/setup docs. Never include real credentials.

Use a documented `LINEX_` configuration namespace. At minimum define:

- `LINEX_ENVIRONMENT`, `LINEX_PUBLIC_URL`, `LINEX_UI_URL`, `LINEX_BIND_ADDR`, trusted proxy CIDRs, and log filter.
- `LINEX_DATABASE_URL` and separate migration URL/credentials where required.
- S3 endpoint, region, bucket, path-style flag, access key, and secret key.
- GitHub OAuth client ID/secret, App ID, private-key file, webhook secret, and API version.
- Hetzner API token, default location/image, and configured network/firewall IDs.
- Envelope-encryption key file/key version.
- Comma-separated Platform Administrator GitHub numeric IDs.
- Pinned Codex CLI version/update source and worker protocol/image version.
- Session cookie name/domain/security settings and retention/scheduler defaults.

Secret values may be sourced from Compose `.env` initially, but private/encryption key settings SHOULD point to mounted files so multiline material is not copied through process listings or generated configuration. Reject unknown production-insecure combinations such as non-TLS public URLs, wildcard trusted proxies, public S3 buckets, or missing encryption material.

Expose an explicit `manager migrate` command. Production deployment runs it once before rolling out replicas; normal Manager startup verifies schema compatibility but MUST NOT have every replica race to migrate. Migrations are forward-only in production, transaction-wrapped where PostgreSQL permits, and accompanied by documented rollback/restore strategy for destructive changes.

Before the first production deployment, an owner-approved ADR MAY authorize a one-time rewrite of unreleased migration history when every database is disposable, the rewrite is documented as reset-required, and clean-install verification replaces compatibility with the abandoned history. Once any environment containing non-disposable data exists, every migration it has applied is immutable and corrections require a new forward migration.

### 21.2 Production topology

Initial simple Compose may use one Manager, one UI, one PostgreSQL, Traefik, and external S3. The same application MUST support multiple Manager/UI VMs behind a load balancer, external PostgreSQL via connection string, and external S3. Linex does not manage production Postgres clustering.

Traefik production routes `/api/*`, `/webhooks/*`, `/worker/*`, `/health/*` to Manager and other routes to UI; supports automatic HTTPS/Let's Encrypt and correct WebSocket/SSE streaming. Never expose Postgres, MinIO/S3 credentials, or internal admin ports.

Containers SHOULD run non-root/read-only with explicit writable mounts where practical. Include health checks, resource guidance, pinned images, graceful shutdown, migrations.

### 21.3 Health, shutdown, and config revisions

- Liveness: process/event loop alive.
- Readiness: valid config and DB access, not every external provider.
- Shutdown: stop claims, finish/return short transactions, release/expire leases, close SSE, direct workers to reconnect.
- Manager restart cannot orphan durable commands/tasks/webhook effects.

Platform settings—global concurrency, location/server/image allowlists, CLI version, timeouts, limits, retention bounds, retries, maintenance—are revisioned/audited. New revisions affect newly resolved executions unless an explicit safety fence applies.

## 22. Observability and operations

Use Rust `tracing` with correlation/request, organization/project/task/execution/worker (when authorized), provider/operation/attempt/latency/result, and job/lease/fencing fields.

Logs go to stdout/stderr and Compose logs. Never log tokens, secret values, OAuth codes, auth bundles, or full untrusted payloads. Use safe IDs/hashes and separately restricted raw-webhook storage.

Admin dashboard shows Manager version/replicas, queue depth/age/leases, worker states, concurrency, provider/credential health summaries, outbox/reconciliation failures, retention failures, maintenance/settings, and CLI update notice.

Worker admin actions are predefined: cancel execution, retry cleanup, delete, quarantine. No arbitrary Linex remote shell.

## 23. Backups and disaster recovery

Document/provide automation hooks for:

- Encrypted PostgreSQL backup every 6 hours, retained 30 days.
- Encrypted S3 backup/versioned replication daily, retained 30 days.
- No worker snapshots.
- Quarterly restore rehearsal.
- RPO target 6 hours; RTO target 4 hours at initial scale.

External production DB/storage means backups are an operations responsibility, not necessarily a Compose sidecar. Include commands/runbooks/verifications. Purged artifacts may remain encrypted in backups for up to 30 days; document this. Preserve tenant isolation on restore and store encryption-key recovery separately from data.

## 24. Security requirements

Implement and test at least:

- TLS-only production and explicit trusted-proxy handling.
- OAuth/session protections above.
- Per-user, per-IP, and webhook rate limits.
- Request/file/count/decompression/pagination limits.
- Parameterized SQL, least privilege, RLS.
- Safe Markdown and no untrusted HTML/script rendering.
- SSRF defenses for endpoints, registries, redirects, webhooks, objects.
- DNS/IP validation rejecting loopback/link-local/metadata/private where public-only; handle redirects/rebinding.
- Path traversal, symlink, archive bomb, Git URL, filename validation.
- Constant-time signatures/tokens; token hashes when recovery unnecessary.
- AEAD for recoverable credentials.
- Short-lived scoped GitHub/worker/object tokens.
- Lockfiles, dependency vulnerability/license scans, secret scanning.
- CSP, frame restriction, referrer policy, appropriate browser headers.
- No tenant existence/identifier leaks.
- Security audits without secret leakage.

Rootless Docker/public egress reduce rather than eliminate risk. Document residual risk, keep workers tenant-affined, and delete when cleanup confidence is imperfect.

## 25. Testing strategy

### 25.1 Unit tests

Exhaustive/table-driven tests for task/execution transitions, eligibility/commands, RBAC, settings resolution/version conflict, scheduling/backoff/billing boundary, secret grants/redaction, Git ancestry/path policy, retries/outbox classification.

### 25.2 Database and isolation

- Clean/upgrade migrations.
- Catalog enforcement that no application-callable stored routine or business trigger exists and every permitted RLS-only helper matches its explicit allowlist and safety attributes.
- Runtime role cannot bypass RLS.
- Guessed cross-tenant IDs fail for APIs, objects, SSE.
- Lease fencing rejects stale results.
- Concurrent duplicate webhooks create one task/effect.
- Concurrent credential refresh yields one winning generation.
- Concurrent settings updates conflict rather than overwrite.

### 25.3 Provider contracts

Provider-neutral conformance suites and fakes for Plane, GitHub, Hetzner, Codex, S3. Cover signature, pagination, rates, retry, duplicate/out-of-order, denial, missing resources, reconciliation. Live tests are explicit optional local commands, not normal CI.

### 25.4 Worker/security

- Agent cannot read Supervisor identity/files or gain sudo/host Docker.
- GitHub token absent from agent-visible args/config/logs.
- Network blocks metadata/private/SMTP and permits expected public traffic.
- Malicious filenames/symlinks/submodules/evidence/attachments cannot escape.
- Cancel terminates descendants/containers; cleanup idempotent.
- Reimage/reuse proves new generation/no old tenant data or deletes instead.
- Log/evidence caps preserve final diagnostics.

### 25.5 Integration scenarios

Automate at least:

1. Plane eligible → readiness → implementation → ready PR → approval + merge command → Plane done.
2. Duplicate/out-of-order Plane events.
3. Readiness questions → teardown → answer → implementation.
4. Changes requested → same-branch revision.
5. Free-form steering selecting a requested library.
6. Cancel during provision/Codex/validation/review.
7. Retry preserves PR; restart uses fresh branch.
8. Human branch push then agent continuation.
9. Conflict repair.
10. Failed checks → one repair → feedback.
11. Direct human merge + delayed Plane sync.
12. Rate-limit pause/resume + concurrent refresh.
13. Capacity pause/recovery.
14. Manager crash after durable intent before effect; outbox completes once.
15. Worker loss/fencing/safe retry.
16. Secret revocation queued vs active.
17. Retention purge/unauthorized object access.

Full production-like failover environment is not required, but lightweight multi-process lease/idempotency tests are.

### 25.6 UI and accessibility

Playwright covers login/no-access/roles, setup/validation, task search/timeline/live reconnect, feedback/cancel/retry/restart/evidence/review/merge, secret warnings, and admin maintenance/worker/outbox.

Automated a11y and keyboard-only critical paths are release blockers for WCAG 2.2 AA. Track practical AAA improvements separately.

## 26. CI and developer commands

Top-level Make targets at least:

```text
make dev
make stop
make test
make test-unit
make test-integration
make test-e2e
make lint
make fmt
make generate
make migrate
make compose-smoke
```

CI runs Rust format, Clippy with warnings denied for owned code, Rust tests, frontend format/lint/Svelte check/unit/build, OpenAPI client drift, migration clean/upgrade, images/Compose smoke, dependency/license/secret scans, and deterministic fake-provider Playwright/a11y flows.

Pin toolchain/package manager versions. Use `pnpm` for UI. Generated files are reproducible/documented.

## 27. Implementation milestones

Each milestone delivers working vertical behavior, migrations, tests, docs, and no exposed broken placeholder marked complete.

### 1 — Foundation

Workspace/crates/UI, Make/Compose/Postgres/MinIO; config/tracing/health/migrations/OpenAPI; core ID/time/error/event primitives.

### 2 — Identity and tenancy

GitHub OAuth/sessions/admin; organizations/members/project roles/RLS/audit; no-access/admin org creation.

### 2R — Rust-owned business logic migration

Before Milestone 3 begins, migrate session, identity, tenancy, authorization, idempotency, cleanup, and transition behavior from PostgreSQL routines/triggers into the Rust domain, application, and persistence-adapter layers. Retain PostgreSQL as authoritative durable state and as the declarative integrity/RLS boundary. Rewrite the unreleased migration baseline under ADR-0016, require local database reset, prove behavior/concurrency/isolation parity, and prevent new application-callable stored routines or business triggers through source and catalog checks.

Implementation-plan package M2.6 is intentionally skipped. Its already-delivered append-only audit foundation remains in M2.3; project deletion/recovery begins in M3.4; audit browsing/export belongs to M9.4; and organization/user destructive lifecycle plus physical purge belongs to M9.6a. Every Milestone 3–10 package is gated on completion of Milestone 2R.

### 3 — Projects and connections

Project lifecycle/versioned settings; Plane/GitHub connections; setup wizard/health; provider ports/fakes.

### 4 — Tasks and durable orchestration

Webhook ingestion/dedupe; state machines, jobs, leases/fencing, outbox; task list/detail/timeline/SSE.

### 5 — Credentials and secrets

Codex account/API key, encryption/health/rate; OCI broker/grants/runtime env; concurrent refresh.

### 6 — Hetzner workers

Compute/availability/scheduler/provision/enroll; Supervisor/agent/rootless network/resources; heartbeat/cancel/loss/delete/rebuild.

### 7 — Codex execution

Context/readiness/scripts/pinned runtime/model fallback; output/log/redaction/Playwright/web; deterministic validation/evidence.

### 8 — GitHub collaboration

Trusted Git/branch/commit/push/PR; reviews/commands/revisions/conflict/check repair/merge; Plane synchronization.

### 9 — Operational UI/admin

Dashboards/logs/evidence/notifications/integrations/audit/export; scheduling/maintenance/workers/outbox; retention/backups docs.

### 10 — Hardening/release

Integration/E2E/security/a11y matrices; multi-process semantics/load; threat model; operations/upgrade/restore; license/notices.

## 28. Initial scale targets

Design/test for at least 100 organizations, 1,000 projects, 10,000 retained tasks/executions, 10 concurrent workers, and 100 UI sessions. These are not hard product caps. Use cursors/bounded queries and avoid tenant-wide scans. A single initial VPS is best-effort, but correctness never assumes one process.

## 29. V1 definition of done

V1 is complete only when:

- Primary real-account Plane → GitHub → Plane lifecycle works.
- Roles/tenancy enforced in API, streams, objects, DB defense, UI.
- Malicious repo cannot obtain platform/control-plane/other-tenant credentials/data under documented model.
- Duplicate events, restarts, worker loss, cancel/retry, eventual provider drift are deterministic/tested.
- Codex results independently verified before ready/merge/completion.
- No critical state is process-local; multiple Manager replicas are safe.
- Setup/recovery/deploy/backup/security limits documented.
- CI/integration/E2E/a11y pass.
- Non-goals remain disabled, not partially supported.

## 30. Future-compatible extension points

Do not implement in v1, but avoid making them require replacement of core domain concepts:

- Multiple repos/project/task.
- GitLab/other Git providers.
- Linear/Jira/GitHub Issues/self-hosted Plane.
- More compute providers/regions/architectures.
- Self-hosted Linex.
- Private submodules/more credential brokers.
- Authenticated preview tunnels.
- Billing/budgets/stable egress IP.
- External MCP/skills/plugins with permission/secret system.
- Separately deployed scheduler/worker-gateway/outbox.

Extension should add adapter/capability/cardinality/deployment mode—not weaken isolation or use provider payloads as domain state.

## 31. License

The public repository MUST use **PolyForm Shield 1.0.0** from <https://polyformproject.org/licenses/shield/1.0.0/>, with **Linus Thorsell** as copyright holder.

Intent: users may use/modify Linex to perform development work, including commercial products, but may not resell Linex itself or offer a competing Linex product/service. PolyForm Shield is source-available rather than OSI-approved open source. Include unmodified official license text in `LICENSE`, retain required notices, and have qualified counsel review licensing/commercial distribution before launch.

## 32. External API baseline and compatibility

These provider assumptions were reviewed on September 3, 2026. They are implementation references, not permission to skip contract tests:

- Plane REST/auth/rate limits: <https://developers.plane.so/api-reference/introduction>
- Plane webhook headers/signature/retries/events: <https://developers.plane.so/dev-tools/intro-webhooks>
- Plane work-item migration: <https://developers.plane.so/api-reference/issue/overview>
- GitHub webhook signature verification: <https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries>
- GitHub App permission selection: <https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/choosing-permissions-for-a-github-app>
- GitHub webhook events/headers: <https://docs.github.com/en/webhooks/webhook-events-and-payloads>
- Hetzner Cloud API, including server rebuild: <https://docs.hetzner.cloud/reference/cloud>
- Hetzner changelog entry adding rebuild `user_data`: <https://docs.hetzner.cloud/changelog>
- Hetzner hourly rounding/server/IP billing behavior: <https://docs.hetzner.com/cloud/billing/faq/>

Pin an explicit supported GitHub REST API version in configuration and requests. Encapsulate external request/response versions in adapters, store the provider API version with diagnostic deliveries when available, and tolerate additive response fields. Before upgrading a provider client/API version, run its contract suite and record the change in an ADR/changelog. A provider API change must fail a connection health check or pause affected work with a stable code—not silently corrupt domain state.

## 33. Remaining implementation discretion and change control

There are no known unresolved product decisions required to begin v1. The implementation agent may choose details that do not change externally observable policy, including exact SQL table/column names, internal module names, UI composition, provider HTTP library, bounded batch sizes, and one of the approved AEAD algorithms.

Create a short ADR before making a choice that materially affects security boundaries, persisted compatibility, provider permissions, public API shape, worker isolation, or replacement of an approved technology. ADRs explain context, decision, alternatives, consequences, and which requirements/tests enforce it.

The Rust-owned business-logic boundary and the one-time pre-deployment migration rewrite are fixed by ADR-0016. Adding an application-callable stored routine, a business trigger, or a new exception to the RLS-helper allowlist is an architectural change and requires an owner-approved superseding ADR.

The implementation MUST NOT reinterpret a future-compatible extension point as v1 scope. Any discovered need to weaken a MUST, expose a new credential class, broaden provider permissions, make data public, or change a role/workflow requires an explicit specification change approved by the product owner.
