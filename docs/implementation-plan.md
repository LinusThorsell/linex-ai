# Linex AI v1 implementation plan

This plan decomposes the ten product milestones and the required Milestone 2R architecture bridge in spec section 27 into ordered, reviewable work packages. Package IDs are stable traceability anchors. Work proceeds in order unless a package explicitly permits parallel work; a milestone is complete only when every package in it satisfies its completion criteria, documentation is current, and no broken placeholder is exposed as complete.

## Delivery rules

- `spec.md` is authoritative. The conflict precedence in section 1 applies to every package.
- Each package should normally fit one focused pull request. If its migration, security boundary, and user-visible behavior cannot be reviewed independently, split it while retaining the package ID as a parent.
- Provider development uses deterministic fakes first. Live-provider checks are explicit gates, never default CI dependencies.
- A fake must use the same application services, transactions, ports, commands, authorization context, and state transitions as its live adapter. Test-only shortcuts around production boundaries do not qualify as vertical-slice evidence, and fake providers MUST be rejected by production configuration validation.
- A package that changes security boundaries, persisted compatibility, provider permissions, public API shape, worker isolation, or an approved technology requires an ADR before implementation.
- Business rules, authorization decisions, validation, transitions, idempotency semantics, cleanup policy, and orchestration live in Rust domain/application code. PostgreSQL adapters use explicit parameterized SQL and transactions; production Rust never calls user-defined database routines, and migrations add no business triggers. Only ADR-0016-allowlisted, side-effect-free RLS helpers are permitted.
- Milestone 2R is a hard gate: do not begin or merge Milestone 3–10 implementation until M2R is complete. During the gate, fix or review M1–M2 behavior only when it supports the migration or closes a security/correctness defect without deepening the legacy routine dependency.
- Every vertical slice includes migrations, API/UI behavior as applicable, tests, observability, audit coverage, and operator/developer documentation. “Done” never means schema or UI scaffolding alone.
- A suffixed package such as `M6.5a` is independently reviewable. Its unsuffixed ID remains a non-implementing parent traceability anchor and is complete only when all named children and their combined acceptance tests pass.

## Milestone 1 — Foundation

| Package                                                         | Relevant spec               | Dependencies    | Concrete deliverables                                                                                                                                                                                | Required tests                                                                                                                 | Completion criteria                                                                                                          | Security implications                                                                                                                                 |
| --------------------------------------------------------------- | --------------------------- | --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M1.1 Repository, toolchain, and license baseline**            | §§2.3, 7, 21, 26, 31        | None            | Pinned Rust/Node/pnpm toolchains; workspace and UI manifests; top-level Make targets; `.env.example`; official unmodified PolyForm Shield license and notices; contribution/setup skeleton           | Toolchain/version assertions; Make-target smoke; license/secret scan                                                           | Fresh checkout resolves pinned tools and documented commands without real credentials                                        | Prevent dependency drift and secret commits; legal text must be exact and counsel review remains a release gate                                       |
| **M1.2 Dependency boundaries and domain primitives**            | §§3, 5–7, 18                | M1.1            | Crate/module boundaries; UUIDv7, UTC time, safe error taxonomy, correlation IDs, actor/tenant contexts, domain event and port traits; architecture dependency rules                                  | Unit/property tests for IDs, dates, errors; forbidden-dependency/cycle check                                                   | Domain compiles without transport, persistence, or provider dependencies; provider types do not enter domain                 | Establishes isolation and prevents provider-controlled payloads becoming authority                                                                    |
| **M1.3 Configuration, tracing, health, and API contract shell** | §§18, 21.1, 21.3, 22        | M1.1–M1.2       | Typed `LINEX_` config with production safety validation; secret-file inputs; structured tracing/redaction; liveness/readiness; `/api/v1` OpenAPI generation and deterministic TS client shell        | Config table tests including insecure combinations; health tests; log leak tests; OpenAPI/client drift test                    | Invalid or insecure production config fails safely; health semantics match spec; generation is reproducible                  | Trusted-proxy, TLS, key, URL, and log defaults are security-sensitive; no secret values in diagnostics                                                |
| **M1.4 PostgreSQL migration and RLS foundation**                | §§5.3, 6.3, 6.7, 21.1, 25.2 | M1.1–M1.2       | Separate migration/runtime roles; explicit forward migrations; transaction-local tenant/admin context helpers; initial identity/tenant scaffolding; migration command and schema compatibility check | Clean/upgrade migration tests; pooled-connection context reset; runtime cannot own/bypass RLS; platform-context negative tests | Multi-replica-safe schema baseline exists and startup never races migrations                                                 | RLS is defense in depth, not a replacement for RBAC; nullable tenant filters and runtime bypass are prohibited                                        |
| **M1.5 Local stack and CI skeleton**                            | §§6.4, 21, 25–26            | M1.1, M1.3–M1.4 | One-command Compose with Manager hot reload, UI HMR, PostgreSQL, ADR-0007 local S3/init, availability-only fake services; optional Traefik profile; CI stages and safe reset docs                    | Compose health/smoke; private object round trip; fake availability; CI runs format/lint/unit/generation/migrations/scans       | `make dev`, `make stop`, `make compose-smoke`, and current infrastructure `make test-e2e` work from documented prerequisites | No public buckets/databases/internal ports; runtime/migration credentials separate; synthetic data only; containers least-privileged where compatible |

### M1.3 implementation record

M1.3 is represented by the outer `linex-manager` crate, ADR-0004, ADR-0005, the typed configuration and request/health/tracing modules, `openapi/manager-v1.json`, the generated Manager UI Fetch client, and deterministic generation/policy tooling. Its adversarial tests cover verified production database TLS, aggregate proxy wildcards, trusted-edge forwarding schemes, cookie-origin compatibility, bounded/redacted secret inputs, exact health/error behavior, safe tracing fields, dependency regressions, and generation drift.

The readiness probe deliberately remains unavailable in this package: M1.4 must supply the real PostgreSQL access/schema probe before readiness can return 200 in a deployed composition. M1.4 also owns SQLx, migrations, roles, and `manager migrate`. M1.5 owns Compose, provider fakes, hot reload, and external service wiring. M1.3 adds no business endpoint, persistence, provider SDK, session behavior, SSE, worker, or Svelte component.

### M1.4 implementation record

M1.4 is represented by accepted ADR-0006, `linex-persistence-postgres`, forward-only schema versions 1–2, the explicit `linex-manager migrate` workflow, and the PostgreSQL-backed readiness adapter. The crate graph is Manager → persistence adapter → application/domain, with application → domain; SQLx, pools, connections, migrations, transactions, and driver errors remain private to the adapter. The production service configuration retains only the runtime credential, while the explicit migration command loads both identities long enough to construct redacted adapter-owned connection options and verify that they are distinct.

The database foundation contains only `linex.users` and the RLS-protected `linex.organizations`. It uses application-generated UUIDv7 identifiers, database UUID-version checks, `timestamptz`, no JSON or synthetic RLS table, forced fail-closed RLS, a fixed `NOLOGIN` `linex_runtime` capability role, and transaction-local typed tenant/platform contexts. Runtime readiness checks PostgreSQL 18 compatibility, UTC/session settings, role membership and attributes, ownership, grants, schema/RLS shape, and the exact version/checksum history; it never changes schema. The digest-pinned disposable PostgreSQL harness proves clean, repeated, upgrade, concurrent, failed/interrupted, corrupted-history, least-privilege, RLS/context-reuse, readiness, TLS hostname/chain, and canary-redaction behavior and removes only its own resources.

M1.5 still owns the development Compose stack, hot reload, fake services, and Compose smoke. M2.1 owns OAuth identity fields and behavior; M2.3 owns organization attributes/membership/administration; M2.4 owns RBAC; M2.5 owns business repositories and expands RLS to later tenant tables. M9.6b widens schema compatibility for rolling deployment when needed, and M9.6c owns backup/restore automation and recovery proof.

### M1.5 implementation record

M1.5 is represented by the fixed `linex-dev` Compose project, digest-pinned Manager/UI/object-store development images, exact local PostgreSQL bootstrap, one-shot migrator, private object initialization, four availability-only WireMock identities, optional file-provider Traefik edge, isolated Compose harness, active development/reset/stop/E2E Make workflows, and eight-job GitHub Actions workflow. ADR-0007 records the approved replacement of the archived MinIO Community Edition line, which has an unpatched distributed-mode advisory, with VersityGW 1.7.0 for local/CI protocol smoke only; it does not select a production S3 implementation.

PostgreSQL remains the ADR-0006 18.6 image and schema version 2. Bootstrap creates only synthetic local identities with the exact capability-role membership; only `manager-migrate` mounts both URLs, while every Manager uses the ordinary non-migrating `serve` entrypoint with the runtime URL alone. PostgreSQL owns PID 1 so the dropped-capability container can shut down cleanly without restoring `CAP_KILL`. Database, storage, and fake networks are internal; Manager cannot reach storage or fakes. Direct Manager/UI and optional proxy ports are loopback-only. The development edge retains its fixed default, while smoke selects a non-overlapping private subnet and matching proxy trust `/32`. Read-only source mounts, named writable caches/data, read-only roots, dropped capabilities, `no-new-privileges`, bounded tmpfs/PIDs, and the narrowly documented PostgreSQL root/capability exception establish the tested local container boundary.

The Compose contract proves clean render/start, schema/role/ownership/grant/RLS/readiness, real source reload and token-protected UI HMR, idempotent private-bucket initialization, signed unique-key upload/download/hash/delete, unsigned denial, bounded fake availability/nonselection, routing and forwarding-spoof safety, graceful PostgreSQL stop/start persistence, non-overlapping smoke IPAM, credential canaries on success/failure, exact repeated-run cleanup, and cleanup after an injected failure. The confirmed reset targets only `linex-dev`; normal stop preserves data. Repository policy rejects floating or unrecorded images/actions, wildcard ports, privilege/host networking/socket mounts, public object policy, Manager migration credentials, production fake selection, every GitHub secret-expression form, job permission overrides, checkout credential persistence, and `pull_request_target`.

M1.5 adds no provider port/adapter or behavior, Manager S3 adapter, authentication/session, tenant business repository, task/job/worker workflow, product UI route, production image/deployment, TLS/Let's Encrypt automation, or backup/restore system. M2 owns identity/tenancy; M3.1 owns neutral provider ports, behavioral fakes, conformance and production fake rejection; later object packages own Manager S3 authorization; M4.7 owns the product walking skeleton; M9.6b owns production routing/TLS and M9.6c owns backup/restore.

### Milestone 1 completion audit

- M1.1: exact Nix/Rust/Node/pnpm toolchains, licenses/notices, lockfiles, Make baseline, and secret scanning remain enforced.
- M1.2: domain/application dependency boundaries and UUIDv7/time/error/event/port primitives remain independent of transport, persistence, and providers.
- M1.3: typed/redacted configuration, trusted-proxy semantics, health/tracing, versioned API shell, and deterministic OpenAPI/client generation remain green.
- M1.4: PostgreSQL 18.6, explicit forward migration, schema version 2, role/ownership/grant/RLS/TLS/readiness, and exact disposable cleanup remain green.
- M1.5: one-command local infrastructure, real reload/HMR, private S3 protocol smoke, bounded fake identities, local proxy parity, collision-free smoke networking, graceful PostgreSQL stop/start, deny-by-default CI action/permission/secret policy enforcement, failure-path canary scanning, and safe reset/cleanup are implemented without exposing a later-package placeholder as complete.

Milestone 1 establishes only the verified foundation. `make test-walking-skeleton` deliberately remains nonzero until M4.7, and all product acceptance, provider behavior, production deployment, worker isolation, business UI, and release gates retain their existing milestone ownership.

## Milestone 2 — Identity and tenancy

| Package                                                         | Relevant spec             | Dependencies    | Concrete deliverables                                                                                                                                                                                                                                                          | Required tests                                                                                                                                                                                           | Completion criteria                                                                                                                                               | Security implications                                                                                                                                                                                                              |
| --------------------------------------------------------------- | ------------------------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M2.1 GitHub OAuth identity**                                  | §§4.1, 4.5, 18, 19        | M1.2–M1.5       | OAuth state/PKCE/replay flow; exact scopes; numeric GitHub identity and verified-email normalization; OAuth token discard; login/no-access APIs and UI; ADR-0008/ADR-0009 atomic minimum final-format session issuance/validation                                              | OAuth contract/fake tests; replay/state/redirect/failure attacks; verified-primary-email cases; scope assertion; first browser/a11y slice                                                                | GitHub accounts meeting the verified-primary prerequisite can authenticate, no-membership users see no-access, and no human OAuth token persists                  | Login has no repository scope; mutable username/email never authorizes identity; callback-to-session handoff is atomic and session lifecycle remains bounded by ADR-0008/ADR-0009                                                  |
| **M2.2 Server-side sessions and browser request security**      | §§4.2, 21.1, 24           | M2.1            | ADR-0010/schema v4 in-place sessions plus ADR-0011/schema v5 review remediation; pinned sliding renewal; current/user-wide invalidation and atomic rotation ports; authenticated-browser/central CSRF middleware; logout/API/client/UI; production/development browser headers | DB deadline/replica/barrier-race/grant/v3→v4→v5 upgrade tests; HTTP cookie/CSRF/CORS/failure/header attacks; browser logout/storage/multi-tab/a11y; exact-origin CSP, built asset/error caching, and HMR | PostgreSQL enforces policy across replicas; logout is replacement-safe and succeeds only after commit; every composed cookie mutation receives CSRF automatically | Preserves the M2.1 opaque credential/global identity session; prevents fixation, false logout, CSRF, replay, proxy-origin confusion, lineage loss, and cached rolling-deployment asset errors without caching tenant authority     |
| **M2.3 Organizations, membership, and platform administration** | §§3, 4.3–4.5, 8.5         | M1.4, M2.1–M2.2 | Organization/member models; immutable numeric admin allowlist; admin creation/first Owner; exact-email member add; final-Owner invariant; user/org suspension                                                                                                                  | Concurrent final-Owner tests; exact-email/no-directory leakage; admin allowlist and suspension tests, including a multi-org user                                                                         | Invite-only organization lifecycle and membership rules work transactionally                                                                                      | Cross-tenant access requires explicit admin object; user suspension invalidates all of that user's sessions/commands, while org suspension revokes only that tenant context and preserves access to the user's other organizations |
| **M2.4 Project roles and authorization kernel**                 | §§4.3–4.4, 6.3, 18        | M2.3            | Owner/Operator/Developer/Viewer policy; project assignments; explicit authorization decisions; high-impact execution-time recheck; cache/SSE revocation hooks                                                                                                                  | Exhaustive permission matrix; revoked-before-effect; guessed IDs; stale cache/subscription tests                                                                                                         | Every application operation can require a typed authorization result and roles take effect immediately                                                            | UI hiding is never authorization; delayed merge/secret/admin effects fail closed after revocation                                                                                                                                  |
| **M2.5 Tenant RLS and safe projections**                        | §§4.4, 5.3, 6.7, 18, 25.2 | M2.3–M2.4       | RLS policies and repositories for identity/tenant tables; explicit platform repositories; Viewer-safe DTOs; tenant-aware object/SSE authorization seams                                                                                                                        | Cross-tenant API/DB/object/SSE matrix; Viewer response snapshots; pooled transaction tests                                                                                                               | Guessed identifiers reveal neither existence nor protected fields; all tenant jobs carry org ID                                                                   | Direct org IDs on sensitive rows and distinct projections reduce accidental source/secret disclosure                                                                                                                               |
| **M2.6 Skipped — scope redistributed**                          | §§4.5, 8.5, 20            | M2.3–M2.5       | No implementation package. M2.3 retains its audit foundation; M3.4 owns project logical deletion/recovery; M9.4 owns audit browsing/export; M9.6a owns organization/user destructive lifecycle and physical purge.                                                             | Covered by the receiving packages and their end-to-end audit/delete/restore/purge matrices                                                                                                               | No M2.6 branch or compatibility layer is created; the required product behavior remains assigned                                                                  | Deferring destructive operations avoids a throwaway pre-orchestration intent model while preserving immediate-denial, audit, tenant-isolation, and recovery requirements                                                           |

### M2.1 implementation record

M2.1 is represented by accepted ADR-0008 and ADR-0009, provider-neutral identity/OAuth/session ports in `linex-application`, bounded identity values in `linex-domain`, the OAuth-only internals of `linex-provider-github`, schema version 3 and narrow PostgreSQL adapters, the four `/api/v1` authentication operations, generated TypeScript client, SvelteKit login/completion/no-access routes, the behavioral OAuth fake, and the first pinned Chromium/axe slice. The Manager remains a modular monolith and the UI remains an independently deployable service with no database or provider credential.

The authorization flow uses 256 bits each for state, browser binding, and PKCE verifier, S256, a ten-minute database attempt, hash-only state/binding storage, host-only HttpOnly SameSite=Lax cookies, an atomic one-time claim that clears protocol secrets before provider calls, fixed callback/completion destinations, exact-Origin POST checks, and persisted pre-authentication rate limits with bounded `Retry-After` metadata. A five-minute one-time completion result transports only a stable outcome and cannot authenticate. Successful attempt finalization, prior-session rotation, final session insertion, and authenticated completion insertion commit in one PostgreSQL transaction before cookies are emitted. Callback infrastructure failures still clear the binding and redirect to the fixed query-free UI path, with only a typed failure category and request ID logged. Production provider origins are fixed, redirects and ambient proxies are disabled, connect/request/whole-discovery deadlines and body/page limits are enforced, and both the token response and REST `X-OAuth-Scopes` headers must report exactly `read:user` plus `user:email`.

The OAuth adapter alone sees the human access token. It holds it in zeroizing bounded memory only while requesting `GET /user` and paginated `GET /user/emails`, then destroys it and any returned refresh token. Neither token crosses the application port or has a database/browser/API representation. OAuth and the future GitHub App are independent configuration/credential families; an OAuth-only production deployment requires no App ID, key, webhook secret, or repository permission.

GitHub numeric identity is a positive `bigint` with a unique constraint and transaction-scoped advisory lock, so concurrent first logins converge on one Linex user. Login and display name are bounded mutable metadata. GitHub requires a verified primary email before issuing the OAuth token; Linex preserves `unverified_user_email` as the safe actionable `oauth_email_verification_required` outcome. If token issuance succeeded but the later complete email snapshot is empty, authentication remains valid but invitation-ineligible. Each successful discovery transactionally replaces the verified-email snapshot; unverified rows are ignored, original bounded values and Unicode-casefold/NFC plus IDNA-ASCII normalized values are retained, normalized values are unique only within one user's snapshot, and email never authenticates or globally merges users. Ambiguous primary/duplicate normalized email, malformed identity data, or contradictory provider output fails closed. Avatars are omitted in v1.

Per the approved M2.1/M2.2 boundary, M2.1 issues and validates the final opaque server-side session format, atomically rotates a prior browser session on successful login, opportunistically purges eligible expired/revoked rows through a bounded narrow database function, and enforces seven-day inactivity and thirty-day absolute deadlines for read-only `/me`. M2.2 schema v5 retains rotation ancestors until the absolute deadline so delayed logout can still traverse replacement lineage. M2.1 deliberately does not renew `last_seen_at`. M2.2 owns sliding renewal, logout, general invalidation, privilege/membership/security revocation, and CSRF for future authenticated mutations; M2.1 has no authenticated mutation or hidden admin operation.

Schema version 3 adds only global pre-authentication/identity/session tables. They are not tenant RLS tables because OAuth begins before organization selection and one global user may later belong to multiple organizations. Runtime access is restricted by exact table grants and private persistence methods; runtime has no direct session `DELETE` and can execute only the bounded expired/revoked-session purge function. Existing tenant forced RLS remains unchanged. The clean and version-2 upgrade harness proves history, ownership, exact grants/function attributes, absence of token columns, replay, atomic handoff commit/rollback, expiry/purge, snapshot replacement, session validation, and concurrent convergence.

The local stack selects the synthetic behavioral OAuth fake by default. Its browser ingress and Manager protocol path use distinct purpose networks, Manager cookies are not forwarded to the fake host, and production rejects fake mode or endpoint injection. Provider contracts cover exact request/token/profile/email behavior, verified-primary rejection, hostile redirects, content types, bodies, timeouts, scopes, ambient proxies, and identity data. The HTTP attack suite covers denial/replay, clean fallback redirects, atomic cookie emission, exact CORS, and retry metadata. The browser suite covers the real redirect/cookie flow, keyboard focus, responsive semantic screens, verified-email states, safe error/request-ID display, clean URLs, and automated accessibility. No real provider credential is used by CI; real OAuth App registration and an explicit manual smoke are documented in `docs/development/github-oauth.md`.

### M2.2 implementation record

M2.2 is represented by accepted ADR-0010 and ADR-0011, forward-only schema
versions 4–5, the
expanded provider-neutral application session ports/types, PostgreSQL lifecycle
adapter, Axum authenticated-browser and CSRF middleware, additive authentication
routes/OpenAPI/generated client, SvelteKit logout flow, and application-owned
browser-header policies. It extends the M2.1 session row and opaque 256-bit
credential in place. There is no JWT, refresh token, second session table,
temporary credential, sticky-session dependency, IP/User-Agent authorization
binding, organization claim, or process-local authority.

Each new session pins its effective inactivity timeout and a separate 256-bit
synchronizer CSRF token. Authentication locks the verifier-hash match and uses
PostgreSQL time for strict seven-day inactivity and thirty-day absolute
boundaries. At exactly `min(24 hours, pinned timeout / 4)`, an eligible request
atomically advances `last_seen_at` and the inactivity deadline, capped by the
unchanged absolute deadline; earlier reads do not write. Schema-v3 sessions are
revoked during the v4 upgrade and require a new login. A narrow
fixed-search-path function locks one existing user so issuance, rotation, and
user-wide invalidation serialize without granting runtime `UPDATE` on users or
`DELETE` on sessions.

Current logout, user-wide revocation, and current-session rotation are distinct
ports. Rotation creates the replacement with new verifier/CSRF values, preserves
the absolute deadline and pinned inactivity duration, links/revokes the old row,
and commits before cookie emission. Logout follows committed replacement
lineage, so logout/rotation races cannot leave the new credential active.
Revocation samples one database clock value only after acquiring its
serialization locks. Rotation ancestors remain purge-ineligible until their
shared absolute deadline, so opportunistic cleanup cannot erase a lineage that
a previously authenticated logout still needs.
User-wide revocation has a transaction-compatible persistence seam for M2.3
user suspension. Multiple global sessions remain allowed; organization
suspension and membership/role removal remain M2.3–M2.5 tenant-authorization
concerns and must preserve unrelated organization access.

The authenticated router parses exactly one canonical host-only cookie, performs
one authoritative authenticate/renew operation, and injects typed identity and
session context. All methods except GET, HEAD, and OPTIONS receive automatic
exact-Origin, JSON content-type, canonical `X-CSRF-Token`, constant-time token,
and optional Fetch Metadata checks. `GET /api/v1/auth/csrf-token` is authenticated
and `no-store`; the UI retains its value only in memory. `POST
/api/v1/auth/logout` returns 204 and clears the exact cookie only after commit.
Confirmed invalid sessions are 401 and clear stale cookies; PostgreSQL failure
is 503 and does not. OAuth callback/completion protocol routes remain outside
session CSRF middleware.

Manager API and SvelteKit UI responses carry the ADR-0010/ADR-0011 CSP, framing,
content-type, referrer, permissions, opener/resource, cache, legacy-XSS, and
environment-specific HSTS policies. SvelteKit production CSP uses automatic
nonces/hashes and contains no `unsafe-inline`/`unsafe-eval`; development limits
those exceptions to Vite HMR. The UI adds only its exact validated runtime
Manager origin to `connect-src`. Hook-handled documents and errors are
`no-store`; adapter-node alone marks successfully resolved fingerprinted assets
immutable. Database tests cover upgrade, deadlines, pinned policy, cleanup,
exact grants, cross-replica operation and barrier-controlled renewal/logout/
invalidation/rotation/purge races. HTTP/browser tests cover malformed and
duplicate credentials/proofs, CSRF/CORS attacks, infrastructure failure, cookie
clearing, headers/exact-origin CSP/built asset caching/HMR, committed keyboard
logout, token-free multi-tab notification, memory-only CSRF state, request-ID
errors, and accessibility.

### M2.3 implementation record

M2.3 is represented by accepted ADR-0012, forward-only schema version 6,
provider-neutral organization/membership/suspension/audit values, controlled
authenticated/member/Owner/platform contexts, the PostgreSQL tenancy adapter,
versioned Manager routes and generated client, and the first organization and
platform-administration SvelteKit slice. It extends the M2.1/M2.2 global
identity and session model; sessions still contain no organization, role, or
administrator claim.

Organizations use UUIDv7 identity, a trimmed NFC 1–120-byte non-unique display
name, active/suspended lifecycle, positive revision, UTC timestamps, and
creating user. Memberships use UUIDv7 identity, one Owner/Member role, one row
per organization/user, positive revision, and UTC timestamps. Every membership
mutation locks the organization before the target membership and owner count,
so concurrent demotions/removals cannot eliminate the final Owner. Physical
membership removal is preserved in append-only audit; re-admission gets a new
membership ID.

Platform authority is reconstructed on every request from the authenticated
user's current GitHub numeric ID and the canonical immutable startup allowlist.
Global and organization-scoped platform contexts are distinct. Cross-tenant
reads commit a required audit row before returning data; administrative and
membership mutations append audit in their authoritative transaction. Audit
records contain UUIDv7 identity, typed actor/scope/action/target, safe bounded
state, optional bounded reason, correlation ID, and UTC time, never email,
credentials, tokens, source, or arbitrary bodies. M9.4 extends this foundation
with audit browsing/export, while M3.4 and M9.6a own logical deletion,
recovery, and destructive-lifecycle behavior.

Admission accepts one complete exact email, reuses the M2.1
Unicode-casefold/NFC/IDNA normalized value, and selects no more than two current
verified-email matches. Per-GitHub-user and sorted normalized-email advisory
locks give snapshot refresh and admission a deterministic serial order. Zero,
ambiguous, unverified, and suspended targets return the same safe result; no
directory, prefix lookup, suggestion, merge, relink, or invitation is exposed.
An email change cannot alter an existing membership.

User suspension takes the existing one-user serialization lock, changes state,
revokes every session through the M2.2 transaction-compatible seam, and appends
audit before one commit. Authentication, issuance, rotation, and M2.3 request
entry recheck active state under the same user-row serialization boundary.
Reactivation never revives a credential. Organization suspension retains
memberships and global sessions, immediately blocks ordinary tenant context,
and leaves the same user's other active organizations accessible; an audited
platform context can inspect/reactivate it.

Schema 6 applies forced RLS to membership, organization idempotency, platform
idempotency, and append-only audit tables and replaces the organization policy
with explicit user-self, active tenant, platform-organization, and
platform-global modes. Initial authorization uses a narrow user-self lookup;
only a successful application authorization result can construct the typed
tenant context installed for later repository work. Organization and
membership creation require actor/operation/scope-bound 16–128-character
idempotency keys and privacy-preserving request fingerprints with a 24-hour
window. Administrative membership fingerprints include the normalized audit
reason. Narrow context-checked database functions delete the exact expired
scoped record under the per-key advisory lock before a key is reused, while
bounded background cleanup remains opportunistic. Mutable resources use strong
`"rev-N"` ETags and `If-Match`; lists use canonical v1 cursors over
`(created_at, UUID)`, default 25 and maximum 100. Query and identifier-path
extractor failures are projected through the same stable JSON error envelope;
malformed identifier paths retain the non-enumerating 404 behavior.

The UI supplies no-access-to-administration navigation, organization listing
and switching, an active/suspended landing shell, Owner member management,
exact-email add forms without autocomplete, a platform list/create/detail
flow, reason-gated audited administration, suspension/reactivation controls,
and a persistent platform-context banner. ADR-0013 applies one official
shadcn-svelte/Tailwind semantic design system to every Manager UI route,
including M2.1/M2.2 authentication and no-access behavior; fonts and icons are
bundled locally for the strict production CSP. Tenant-derived state is
route-local, generation-fenced across every scoped asynchronous continuation,
and discarded on switch. Selected memberships are located through bounded
cursor pages, duplicate organization names include a stable ID suffix, and
creates refresh incomplete keyset collections before later pages are appended.
Members see the explicit pre-M2.4 no-project state.
M2.3 deliberately adds no project capability, provider connection, deletion,
purge product, worker/task/SSE/artifact behavior, audit export, invitation, or
mutable administrator allowlist.

M2.3 audit coverage is exact:

| Operation                                 | Scope                 | Required action(s)                                                         | Commit rule                                                           |
| ----------------------------------------- | --------------------- | -------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| read admin configuration                  | platform global       | `platform.configuration.read`                                              | commit before response                                                |
| list admin organizations                  | platform global       | `platform.organizations.list`                                              | commit before response                                                |
| create organization/first Owner           | platform global       | `organization.create`, `membership.add`                                    | same transaction as both rows and idempotency result                  |
| read admin organization                   | platform organization | `organization.read_as_admin`                                               | commit before response                                                |
| list admin members                        | platform organization | `organization.members.list_as_admin`                                       | commit before response                                                |
| rename/suspend/reactivate organization    | platform organization | `organization.rename` / `organization.suspend` / `organization.reactivate` | same mutation transaction                                             |
| add/change/remove member as Owner         | organization          | `membership.add` / `membership.role_change` / `membership.remove`          | same mutation transaction                                             |
| add/change/remove member as administrator | platform organization | same membership actions                                                    | same mutation transaction                                             |
| read/suspend/reactivate user              | platform global       | `user.read_as_admin` / `user.suspend` / `user.reactivate`                  | read commits before response; mutation includes state/session effects |

All events use an authenticated internal user actor, explicit effective scope,
typed target and internal target ID, safe before/after lifecycle or role/revision
objects, optional required reason, request correlation ID, and database UTC
time. The runtime role cannot read, update, or delete this table.

The authoritative state transitions are:

```text
user active --admin reason + If-Match / revoke-all / audit--> suspended
user suspended --admin reason + If-Match / audit------------> active
                     (reactivation issues no session)

organization active --admin reason + If-Match / audit--> suspended
organization suspended --admin reason + If-Match / audit--> active
                     (membership and global sessions remain)

membership absent --exact eligible email + idempotency / audit--> Owner | Member
Owner <---------------------- If-Match / audit ------------------> Member
Owner | Member -------------- If-Match / audit ------------------> absent
                     (demote/remove denied when Owner count would be zero)
```

### M2.4 implementation record

M2.4 is represented by accepted ADR-0014, forward-only schema version 7, the
complete v1 semantic capability vocabulary, sealed capability-specific
authorization grants, the PostgreSQL project-authority/role adapter, ordinary
Owner and explicitly scoped platform-administrator role routes, and the
deterministically regenerated OpenAPI client. It extends rather than replaces
M2.3 membership, session, transaction-context, RLS, idempotency, and audit
boundaries. Sessions and browser state still contain no organization, project,
role, authorization generation, or administrator claim.

Schema 7 introduces only the final-compatible `projects` authorization root:
UUIDv7 identity, direct organization ownership, creating user, and UTC creation
time. It has no public create route and no provider mapping, readiness,
lifecycle, deletion, or setup behavior; migration-owner integration fixtures
create project roots until M3.4 extends this same table. Project-role
assignments bind one UUIDv7 row to one organization-membership lifecycle and
one same-organization project through composite foreign keys. The database
allows only Operator, Developer, or Viewer, positive revisions, ordered UTC
timestamps, and one assignment per membership/project. Owners have implicit
project authority and explicit Owner assignments are rejected.

The authorization kernel maps every v1 capability to a platform,
organization, or project scope and minimum tier. Operator includes Developer
and Viewer; Developer includes Viewer. Operational status is distinct from all
source-bearing content, logs, evidence, attachments, prompt/output, validation,
artifact-URL, and action capabilities. A typed grant has private construction
and records actor, exact sealed capability, non-null scope, Owner/assignment/
administrator basis, request correlation, current user revision,
organization authorization generation, basis revisions, and PostgreSQL check
time. Transport callers can request an application authorization operation but
cannot construct authority facts, call the raw evaluator, substitute a boolean
or supplied role, omit organization scope, or switch capability/project. The
application lends an unconstructible fact factory only for the duration of its
repository reload and exposes only the resulting typed grant.

Every request loads current active user, organization, membership, project,
and assignment facts from PostgreSQL. Inaccessible and cross-tenant identifiers
fail closed without revealing a project or assignment. The adapter starts every
ordinary protected role transaction by locking and rechecking the active actor,
before it acquires organization/project locks, then rechecks Owner authority in
that transaction. The scoped-administrator path performs the corresponding
active-user and authority checks; RLS remains defense in depth. Organization
suspension blocks ordinary access, while a currently allowlisted, normally
authenticated, reason-bearing scoped administrator may only list or repair role
assignments for recovery.

Each successful membership, organization suspension/reactivation, or project-
role authority change increments the organization's positive monotonic
`authorization_generation` in the same transaction. Member-to-Owner promotion
and membership removal lock, audit, and explicitly delete every assignment;
later demotion or re-admission restores none. Distinct ordinary and scoped-
administrator application recheck operations invoke distinct repository reloads
at effect-execution time; the administrator path first recreates its context
from normal authentication and the current numeric-ID allowlist. Accepted
evidence and request-time facts cannot invoke the test effect; only a
capability-matched fresh recheck proof can do so. Disappearance of an accepted
membership or assignment is normalized to the audited `forbidden` delayed
outcome, while initial requests retain non-enumerating `not_found` behavior.
Independent-pool tests prove accept-then-downgrade, assignment removal, and
membership removal are denied without an effect.
M2.4 adds no cache, SSE endpoint, event feed, `LISTEN/NOTIFY` dependency, task,
merge, secret, deletion, provider effect, or artifact URL.

Role collection routes are
`/api/v1/projects/{project_id}/roles` for current Owners and
`/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles`
for scoped administrators. POST is organization-scoped/idempotent; PATCH and
DELETE require strong revision `If-Match`; lists use bounded canonical
project-and-audience-bound keyset cursors. Admin reads and mutations require a
bounded reason. Admin role lists re-establish numeric allowlist authority and
validate the path-bound cursor before any project lookup, so malformed cursors
cannot create an unaudited existence oracle. Add/change/remove and
per-assignment implicit revocation append safe project-attributed audit metadata
atomically. No M2.4 role UI is exposed: without product-created projects it
would be unusable, so the existing truthful pre-M3.4 state remains.

Verification owns exhaustive role/capability tables, private-construction and
wrong-capability compile failures, version-6 upgrade and clean schema checks,
exact grants/forced RLS/readiness, cross-parent/Owner/uniqueness constraints,
idempotency and CAS, concurrent assignment creation/change/removal, lifecycle/re-admission,
audit rollback/safe fields, barrier-controlled Owner-suspension races for every
role operation, independent-replica invalidation/recheck with exact delayed
denial outcomes, guessed IDs, malformed-admin-cursor no-lookup behavior, HTTP
CSRF/extractor/body/header/cursor/reason behavior, and generated
contract drift.

### M2.5 implementation record

M2.5 is represented by accepted ADR-0015 and forward-only schema version 8.
It separates identity bootstrap, authenticated user-self, ordinary tenant,
project, organization-scoped administration, and platform-global
administration into distinct application repository ports. Ordinary ports no
longer expose cross-tenant operations. Platform ports require a typed
`PlatformAdminContext` whose global or exact-organization scope was recreated
from normal authentication and the current numeric GitHub-ID allowlist; the
existing M2.3/M2.4 reason and transactional audit rules remain authoritative.

Schema 8 enables and forces RLS on all fourteen current product tables. It
adds closed transaction-local identity-bootstrap operations for OAuth,
identity refresh, session protocol, and rate limiting, plus a transient exact
normalized-email discriminator for nondisclosing membership admission. Every
other context rejects bootstrap settings. Identity-table read and write
policies are operation-specific: ordinary tenant visibility never authorizes
global user-lifecycle changes, and GitHub identity refresh or verified-email
snapshot writes remain identity-bootstrap-only. Human project access now
requires a current active user and organization plus either current Owner
membership or a current assignment to that exact project. The trusted Manager
system actor is limited to one explicit active organization,
organization-scoped platform administration is limited to its selected
organization, and platform-global mode cannot read projects or assignments.
Migration-owner maintenance policies make that role's unavoidable owner
authority explicit; runtime still owns no object, cannot bypass RLS, and
receives only verified relation and function ACLs. Missing, malformed, mixed,
stale, committed, rolled-back, errored, canceled, and reused-pool context fails
closed.

Viewer and Developer project projections are distinct Rust and transport
types. `GET /api/v1/projects/{project_id}` returns the minimal Viewer-safe
projection `{id, created_at}` after a current capability check, and its query
selects only those columns. No full DTO is filtered or populated with absent
source fields. Opaque object and subscription authorization contracts derive
organization/project ownership through a persistence resolver, distinguish
Viewer operational access from Developer source access, and require a fresh
authority reload after revocation. They deliberately provide no S3 operation,
presigned URL, task stream, or SSE route. M4.6 and M7.5 supply the real resource
rows/transports and repeat these contracts.

The non-persisted `TenantJob` envelope can be created from sealed authority
only and always contains a private, non-optional organization/correlation
scope. M4.4 owns its eventual durable job schema, queue, lease, retry,
idempotency, payload-version, and fencing policy.

Verification covers clean and schema-7 upgrade migration, exact catalogs and
ACLs, complete canonical `USING`/`WITH CHECK` expressions for every policy,
same-name altered-policy rejection, tenant identity-write denial, all context
modes and pooled reuse, cross-tenant/project/database/API guesses, the complete
role matrix, scoped/global administrators, suspended subjects, trusted Manager
access, Viewer serialization/forbidden-field scans, object/subscription
revocation, and compile failures for forged facts, grants, projections,
resource authority, and tenant-job scope. M2.5 adds no task, execution,
artifact, durable job, object-storage, SSE, provider, project
lifecycle/settings, or deletion behavior.

## Milestone 2R — Rust-owned business logic migration

M2R is a temporary architecture bridge, not a product-scope expansion. It
implements ADR-0016 before provider, project, task, credential, worker, or
collaboration work continues. Migrations 1–8 are an unreleased baseline and may
be rewritten only within this milestone. Existing local databases must be reset
through the scoped workflow; compatibility with the abandoned checksums and
schema is intentionally unsupported.

| Package                                            | Relevant spec                          | Dependencies | Concrete deliverables                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Required tests                                                                                                                                                                                                                                                                          | Completion criteria                                                                                                                                                                                     | Security implications                                                                                                                                            |
| -------------------------------------------------- | -------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M2R.1 Boundary inventory and enforcement**       | §§5.2, 6.3, 25.2, 33; ADR-0016         | M2.5         | Classify every current function/trigger/call site as removable application behavior or allowlisted RLS-only support; add repository source checks rejecting production calls to user-defined routines and migrations containing non-allowlisted routines/triggers; define the exact RLS-helper catalog contract                                                                                                                                                                 | Policy-tool positive/negative fixtures; exact inventory coverage; false-positive checks for PostgreSQL built-ins and migration DDL                                                                                                                                                      | Every legacy routine/trigger and Rust call site has one named M2R disposition, and new violations fail locally/CI before the migration begins                                                           | Guardrails prevent later code from deepening the split while allowing reviewed PostgreSQL locking, atomic DML, server time, and RLS                              |
| **M2R.2 Coordinated Rust and schema migration**    | §§4.1–4.5, 5.2–5.3, 6.3, 6.7, 17, 21.1 | M2R.1        | Replace user/session row-lock helpers with explicit adapter row locks; replace session/idempotency purge and exact expired-key routines with bounded parameterized DML; replace exact-email routine with a narrow typed query; replace project-role business triggers with Rust operations plus declarative constraints; minimize RLS helpers to the M2R.1 allowlist; rewrite migrations 1–8, grants, compatibility checks, and affected adapter tests as one coherent baseline | Existing OAuth/session/tenancy/authorization behavior suites; multi-connection issuance/rotation/logout/suspension/final-Owner/role/idempotency races; transaction rollback/fault tests; exact SQL bounds and PostgreSQL-time behavior; clean and rewritten internal upgrade migrations | No production Rust calls a user-defined routine; no business routine/trigger exists; public behavior, audit meaning, atomicity, replica safety, and RLS isolation match or strengthen the M2.5 baseline | Direct DML grants remain least-privilege and RLS-scoped; removing definer routines must not broaden global identity, session, audit, or cross-tenant access      |
| **M2R.3 Parity qualification, reset, and handoff** | §§21.1, 25–27, 29; ADR-0016            | M2R.2        | Exact `pg_proc`/`pg_trigger`/grant/policy catalog verification; old-schema/checksum rejection; reset-required local/CI/operator documentation; downstream Rust/SQL review checklist; update all implementation records and threat/traceability evidence to the final catalog                                                                                                                                                                                                    | `make fmt`; `make lint`; `make test-unit`; `make test-integration`; `make compose-smoke`; `git diff --check`; clean local bootstrap after confirmed reset; representative query plans; full cross-tenant/context/pool-reuse matrix                                                      | All required checks pass from a clean database, old local databases fail with an actionable reset message, migrations 1–8 are frozen, and M3 can begin under the new rule                               | This is the release gate against weakened RLS, widened grants, lost concurrency guarantees, silent old-schema use, or reintroduction of stored business behavior |

### M2R execution strategy

1. Pause Milestone 3+ implementation and merge M2R.1 first so architectural
   drift is mechanically blocked.
2. Capture the current public, concurrency, audit, and isolation behavior as
   characterization tests before removing each legacy routine.
3. Implement M2R.2 as a coordinated branch or ordered PR stack. Keep each Rust
   repository operation and its rewritten SQL/tests together; never merge a
   state in which a public path has lost atomicity or RLS coverage.
4. Reset disposable local databases whenever rewritten checksums make them
   incompatible. Never edit `_sqlx_migrations` or add a compatibility shim.
5. Run M2R.3 from a clean database and record the final RLS-helper allowlist,
   catalog, grants, and query plans. Freeze migrations 1–8 only after the whole
   gate passes.

M2R intentionally changes persistence implementation, not product behavior or
public API. Any discovered behavior difference is either a regression to fix or
a separate owner-approved spec/ADR decision; it must not be hidden inside the
migration.

### M2R.1 implementation record — complete

M2R.1 is represented by the checker-side-fingerprinted ADR-0016 policy in
`tooling/policies/postgres-boundary-policy.json`, generated exact observations in
`tooling/policies/postgres-boundary-observations.json`, the SQL/Rust lexical enforcement in
`tooling/checks/postgres-boundary.mjs`, its repository adversarial suite, and the `make lint`
gate. Generated observations are evidence rather than authority: refreshing them first validates
the independent delete-only policy, and neither an equal-count policy swap nor a changed routine,
trigger, grant, helper dependency, or Rust SQLx occurrence can authorize itself.

The qualified schema-8 source inventory contains 21 distinct routine identities represented by
26 definitions. Exactly 11 identities/15 definitions have the `rls_only_candidate` disposition;
exactly 10 identities/11 definitions have `remove_in_m2r`. Both observed triggers have
`remove_in_m2r`. All 23 observed SQLx routine-call sites have `remove_in_m2r`: 16 production
legacy sites, one production readiness direct-RLS site, five direct legacy test sites, and one
direct RLS test site. The generated evidence also fixes 31 historical policy definitions (24 in
the resulting catalog), seven policy removals, 40 routine privilege changes, and five exact
compatibility/integration catalog-reference strings. Every observed routine definition, trigger,
and Rust call site carries exactly one named disposition.

The maximum RLS-only candidate set is exactly:

- `try_uuid_v7(text)`;
- `context_organization_id()`;
- `context_user_id()`;
- `context_bootstrap_operation()`;
- `context_is_valid()`;
- `can_access_organization(uuid)`;
- `current_user_is_member(uuid)`;
- `current_user_is_owner(uuid)`;
- `current_user_has_project_access(uuid, uuid)`;
- `context_user_is_active()`; and
- `context_can_access_user(uuid)`.

The delete-only routine debt is exactly `lock_session_user(uuid)`,
`purge_expired_sessions(integer)`, `purge_expired_platform_idempotency(integer)`,
`purge_expired_organization_idempotency(integer)`,
`delete_expired_platform_idempotency(uuid, bytea)`,
`delete_expired_organization_idempotency(uuid, uuid, bytea)`,
`delete_expired_project_role_idempotency(uuid, uuid, text, bytea)`,
`eligible_user_by_verified_email(text)`, `enforce_assignable_project_membership()`, and
`enforce_owner_has_no_project_assignments()`. The two delete-only triggers are
`project_role_assignments_assignable_membership` and
`organization_memberships_owner_has_no_project_assignments`.

The 17 production SQLx debt sites are fixed as follows:

- `authorization.rs`: one `lock_session_user` and one
  `delete_expired_project_role_idempotency` site;
- `compatibility.rs`: one readiness site containing one `context_is_valid` and two
  `can_access_organization` calls;
- `context.rs`: one `lock_session_user` site;
- `oauth.rs`: one `lock_session_user` and one `purge_expired_sessions` site;
- `session.rs`: one `lock_session_user` and one `purge_expired_sessions` site; and
- `tenancy.rs`: one `delete_expired_platform_idempotency`, one
  `delete_expired_organization_idempotency`, two `eligible_user_by_verified_email`, two
  `lock_session_user`, two `purge_expired_organization_idempotency`, and one
  `purge_expired_platform_idempotency` site.

The review-to-regression closure is exact:

| Review finding                                              | Enforcement                                                                                                                                      | Repository regression (all in `postgres-boundary.test.mjs`)                                                                                                     |
| ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Editable inventory could self-authorize equal-count swaps   | Checker-side policy fingerprint plus delete-only identity/hash/call-site multisets                                                               | `the checker-side ADR anchor rejects edits to the fixed policy itself`; `generated evidence cannot authorize equal-count routine or caller swaps`               |
| Catalog-reference inventory was not validated               | Exact hashed Rust/ECMAScript catalog-reference extraction and observation comparison                                                             | `catalog reference evidence changes when a compatibility reference is removed or added`                                                                         |
| Quoted routine calls bypassed detection                     | PostgreSQL identifier tokenizer normalizes quoted, mixed, spaced, and folded identifiers                                                         | `quoted, mixed-quoted, case-folded, and spaced routine calls are detected`; `quoted business-routine calls in helper bodies are rejected`                       |
| Isolated Rust literals caused SQLx bypasses/false positives | Only SQLx arguments are resolved through literals, constants, `concat!`, `include_str!`, and query files; unresolved production SQL fails closed | `SQLx analysis resolves concat, constants, include_str, and query files`; `SQLx analysis rejects unresolved production SQL but ignores unrelated literals`      |
| Non-`.rs` compiled sources were skipped                     | Recursive `include!` and `#[path]` traversal independent of suffix                                                                               | `compiled include! sources are recursively scanned regardless of suffix`; `#[path] Rust modules with nonstandard suffixes are scanned`                          |
| Quoted trigger names bypassed detection                     | Delimited-identifier parsing for ordinary, constraint, and event triggers                                                                        | Three `quoted mixed-case … trigger identifiers are parsed and rejected` cases                                                                                   |
| Dynamic DDL could create routines/triggers                  | Dynamic SQL is rejected in procedural blocks and stored routines                                                                                 | Four `dynamic … DDL is rejected` cases covering functions, procedures, ordinary triggers, and event triggers                                                    |
| Later catalog mutations/grants were unmodeled               | Relevant `ALTER`/`DROP`/default/schema-wide forms fail closed; quoted/multi-routine ACL changes and final policy state are modeled               | Security/owner/volatility/search-path/policy mutation cases; schema/default grant, quoted/multi-grant, and policy-drop cases                                    |
| RLS helpers could be used outside policies                  | All migration statements are scanned; only policies and pinned temporary routine dependencies qualify                                            | `RLS helpers are rejected outside policies and approved temporary routine debt`                                                                                 |
| Single-quoted bodies were not inspected                     | Dollar, `RETURN`, atomic, standard, escape, Unicode-escape, multiline, and newline-concatenated bodies are decoded or rejected                   | `single-quoted, escaped, and multiline helper bodies are decoded and inspected`                                                                                 |
| `pg_catalog` calls were blanket-exempt                      | Per-helper call allowlists plus rejection of DML, catalog DDL, locks, signaling/session effects, raising, and unreviewed exception paths         | `RLS helpers permit only their reviewed read-only PostgreSQL builtins`; `RLS helpers reject non-call side effects, row locks, and non-reviewed exception paths` |

M2R.1 changed no migration, grant, constraint, RLS policy, compatibility checker, integration
fixture, public API, or product behavior. The only production Rust adjustment replaced three
runtime string compositions with SQL-equivalent static constants so the checker can resolve
their SQLx arguments; query text, binds, transaction boundaries, lock choice, and result handling
are unchanged. At this M2R.1 handoff, migrations 1–8 remained the M2.5 baseline and were not
frozen by this package.

This record is the immutable pre-migration inventory. M2R.2 consumed its delete-only debt without
changing the fixed policy; at the M2R.1 handoff, M2R.3 and Milestone 2R remained incomplete, so
every Milestone 3–10 package remained blocked.

### M2R.2 implementation record — complete

M2R.2 moved the complete M2.5 business-routine and trigger boundary into typed Rust policy plus
explicit adapter transactions. It changed persistence implementation and the unreleased schema-8
baseline, not HTTP contracts, product roles, audit meaning, or user-visible behavior. No migration
9, checksum compatibility path, migration-history edit, or database reset was introduced.

The coordinated replacement is exact:

| Removed PostgreSQL identity                                                                                                                                                        | Rust/SQL replacement and preserved invariant                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lock_session_user(uuid)`                                                                                                                                                          | The shared adapter `lock_user_state` issues `SELECT lifecycle_state FROM linex.users WHERE id = $1 FOR UPDATE` inside the caller's existing transaction. Session issuance, OAuth finalization, rotation, invalidation, active-tenant entry, user transition, membership, and project-role paths preserve their former missing/inactive/nondisclosing error mappings.                                                                                                                                          |
| `purge_expired_sessions(integer)`                                                                                                                                                  | `CleanupBatchSize` validates `1..=1000`; `SessionCleanupFacts` and `decide_session_cleanup` own the exhaustive revocation/deadline truth table. The adapter locks a deterministic bounded mechanical candidate set with PostgreSQL time and `FOR UPDATE SKIP LOCKED`, passes decoded facts to policy, deletes only approved IDs, and verifies the exact affected count. The restrictive RLS DELETE predicate independently rejects any drift. Rotation ancestors remain until their shared absolute deadline. |
| `purge_expired_platform_idempotency(integer)` and `purge_expired_organization_idempotency(integer)`                                                                                | Typed, bounded adapter CTE/DELETE statements use `transaction_timestamp()`, `(expires_at,id)` order, and `FOR UPDATE SKIP LOCKED`. Cleanup remains opportunistic and cannot decide exact-key replacement.                                                                                                                                                                                                                                                                                                     |
| `delete_expired_platform_idempotency(uuid,bytea)`, `delete_expired_organization_idempotency(uuid,uuid,bytea)`, and `delete_expired_project_role_idempotency(uuid,uuid,text,bytea)` | Ordinary DELETE binds the typed actor, organization where applicable, closed `IdempotencyOperation`, key hash, and expiry predicate after the existing per-key advisory transaction lock. A replay lookup follows before mutation, so a batch backlog can never hide an expired exact key.                                                                                                                                                                                                                    |
| `eligible_user_by_verified_email(text)`                                                                                                                                            | The adapter takes the normalized-email advisory lock, installs the one transaction-local eligible-email value, and executes an exact bounded join returning at most two candidates. `decide_email_admission_cardinality` rejects zero or two candidates before a user lock. The adapter locks the sole candidate user row, repeats the query, and passes both snapshots plus locked state to `decide_email_admission`. Missing, ambiguous, changed, or suspended accounts retain one nondisclosing failure.   |
| `enforce_assignable_project_membership()` and trigger `project_role_assignments_assignable_membership`                                                                             | `decide_project_role_assignment_target` owns the Member/active-user rule. The adapter locks the target user then membership before insert/change. A literal `membership_role='member'`, a check constraint, and a composite foreign key to `(membership_id,organization_id,role)` make an Owner assignment structurally impossible.                                                                                                                                                                           |
| `enforce_owner_has_no_project_assignments()` and trigger `organization_memberships_owner_has_no_project_assignments`                                                               | `plan_membership_mutation` exhaustively decides whether a transition applies immediately or returns typed `OwnerCountRequired` evidence; only then may the adapter query the authoritative Owner count and call `decide_membership_mutation`. Under the organization and membership locks, promotion/removal locks assignments in `(project_id,id)` order, appends one audit per implicit revoke, deletes them, mutates membership, increments authorization generation, and commits all effects atomically.  |

`CleanupBatchSize`, `SessionCleanupFacts`, session-cleanup policy, `IdempotencyOperation`,
`EligibleUserFacts`, preliminary and post-lock email-admission policy, two-stage
membership-mutation policy, and project-role-target policy live in `linex-application`; the
PostgreSQL adapter owns only SQL, transaction context, locking, time, row decoding, and atomic
persistence. Existing domain role, state, ID, revision, reason, correlation, and fingerprint types
remain the public vocabulary.

The final source catalog has 11 logical user-defined routine identities represented by 15
historical definitions, all with the `rls_only_candidate` disposition; zero `remove_in_m2r`
definitions; zero triggers; and zero Rust SQLx calls to user-defined routines. All 11 maximum
helpers remain necessary and policy-only:

- `try_uuid_v7(text)` safely decodes hostile text settings for policy predicates;
- `context_organization_id()`, `context_user_id()`, and `context_bootstrap_operation()` expose
  typed values from transaction-local context to policies;
- `context_is_valid()` enforces the closed, cross-field context-mode contract;
- `can_access_organization(uuid)`, `current_user_is_member(uuid)`,
  `current_user_is_owner(uuid)`, and `current_user_has_project_access(uuid,uuid)` centralize the
  exact policy-only organization and project predicates;
- `context_can_access_user(uuid)` limits global-user visibility and row serialization to the
  closed context; and
- `context_user_is_active()` is the sole `SECURITY DEFINER` helper. Its boolean lookup of only the
  context user, fixed `pg_catalog` search path, migration ownership, runtime-only EXECUTE, and
  exact canonical body are required to break recursive forced-RLS evaluation between users and
  memberships. The other ten final helpers are `SECURITY INVOKER`.

The transaction lock order is actor user first; organization second; actor membership when an
Owner proof is needed; per-request idempotency advisory lock before replay/mutation; target user
before target membership; assignment rows in `(project_id,id)` order; and session row last where
the operation needs one. Exact-email work takes the email advisory lock before its candidate user
row. Verified-email refresh separately takes the GitHub-numeric advisory lock and then normalized
emails in sorted order. Platform user lifecycle takes its existing administrator-state advisory
lock before the target user. Cleanup workers lock only their deterministically ordered candidate
rows and skip contention. These orders preserve replica-safe session/suspension, admission,
final-Owner, assignment, generation, audit, and idempotency outcomes.

The in-place migration rewrite retains all eight versions and their order:

1. Identity/organization foundation and default-deny RLS are unchanged.
2. Only the foundational policy helpers and their exact EXECUTE grants remain.
3. OAuth/identity/session tables remain, while the first session-purge definition and ACL are
   absent.
4. The session-format cutover, constraints, and indexes remain, while the user-lock routine and
   ACL are absent.
5. The occupied version is an intentional transactional no-op: its lineage-retention rule now
   resides in typed application policy and the final restrictive session DELETE policy rather
   than a replacement routine.
6. Membership/audit/idempotency schema remains; idempotency routines and ACLs are absent;
   membership gains the composite `(id,organization_id,role)` key; and narrow direct cleanup ACLs
   plus restrictive expiry policies are installed.
7. Projects and roles remain; both business routines/triggers and the project exact-delete routine
   are absent; `project_role_assignments.membership_role` plus its check and composite foreign key
   enforce Member-only structural integrity.
8. The exact-email routine is absent; final forced RLS adds scoped session DELETE and user-row
   serialization policies and leaves only the canonical 11-helper catalog.

Direct authority is least privilege. Runtime gains DELETE only on sessions and the two
idempotency tables. Session deletion requires a valid `session_protocol` or `oauth_protocol`
identity context and the exact lineage-aware expiry predicate. Idempotency deletion is the
intersection of the existing actor/organization/operation policy and a restrictive PostgreSQL-time
expiry policy. PostgreSQL requires UPDATE privilege for `SELECT ... FOR UPDATE`, so runtime gains
only column-level `UPDATE(id)` on the two idempotency tables; restrictive UPDATE policies expose
only expired scoped rows for locking and use `WITH CHECK (false)` to reject any mutation. Existing
narrow user lifecycle-column privilege is sufficient for row locking; a separate permissive
serialization policy exposes only `context_can_access_user(id)` and cannot authorize a
non-platform row change. No runtime ownership, broad routine execution, TRIGGER, REFERENCES,
TRUNCATE, MAINTAIN, schema CREATE, or `BYPASSRLS` was added.

Readiness now asserts the exact 11-function catalog and SHA-384 canonical definition of every
helper, the sole definer, zero non-internal triggers, 45 relation privileges, six column
privileges, 22 routine ACL changes, 30 final policies and their canonical expressions, 120 column
attributes, final indexes/constraints, ownership, forced-RLS state, and the absence of all ten
removed routine signatures. Production readiness queries `pg_catalog` and ordinary tables only;
it invokes no helper. The integration harness additionally replaces one helper body under the
same signature and proves readiness fails until the canonical body is restored.

The regenerated M2R.1 observations contain 15 retained routine definitions, no removable
definitions, no triggers, no Rust call sites, 37 historical policy-helper references, 30 final
RLS policies, seven policy removals, 22 routine grant/revoke statements, and 17 exact
compatibility/integration catalog references. The fixed policy SHA-256 remains
`2d66ef81a88232d615ede6d19a2853d70ccc38dd441d28e96b7cc89e19fdd6c2`.

The 2026-09-09 independent-review remediation maps each finding to implementation and regression
evidence:

| Finding                                                                         | M2R.2/spec/ADR-0016 disposition                                                               | Implementation                                                                                                                                                                                   | Regression evidence                                                                                                                                                                            |
| ------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Session cleanup eligibility remained in adapter SQL                             | Valid blocker under §§5.2–5.3, 6.3, and the typed-policy replacement criterion                | Added typed revocation/deadline facts and a Rust cleanup decision; adapter SQL now supplies only bounded PostgreSQL-time candidate locking and DML, while RLS stays independent defense in depth | Exhaustive 12-case application truth table plus database-valid policy-equivalence matrix and existing session `SKIP LOCKED` contention case                                                    |
| Ambiguous exact-email admission locked a candidate before rejecting cardinality | Valid nondisclosure/error-parity blocker under §4.1 and the exact-email replacement criterion | Added a typed preliminary cardinality decision before the sole candidate user lock; retained the post-lock snapshot/state revalidation                                                           | Unit zero/one/two-candidate matrix plus two-connection locked-first-of-two regression that returns canonical `EligibleAccountNotFound` within a bounded timeout                                |
| Adapter fabricated an Owner count                                               | Valid Rust-ownership blocker under §§5.2–5.3 and the membership-trigger replacement criterion | Split membership policy into an exhaustive transition plan and typed `OwnerCountRequired` continuation; the adapter queries the authoritative count only on that request                         | Exhaustive six-transition application matrix, one/two-Owner resolution cases, and existing multi-connection final-Owner assertions                                                             |
| Idempotency cleanup lacked locked-oldest-row coverage                           | Valid bounded-concurrency blocker under §§6.3, 17, 25 and the M2R.2 race matrix               | Kept the bounded `(expires_at,id)` `FOR UPDATE SKIP LOCKED` implementation unchanged after exercising its actual runtime-role path                                                               | Separate platform and organization two-pool cases lock the oldest expired row, prove an unlocked row is deleted without timeout, retain the lock holder, then delete it on the next cleanup    |
| Project-role race tests did not force overlap or both commit orders             | Valid atomicity/race blocker under §§6.7, 20, 25 and the M2R.2 race matrix                    | Added test-only one-shot barriers immediately after organization or target-user locks; production lock order and mutation code are unchanged                                                     | Six forced cases cover assignment-first and promotion/removal/suspension-first, prove the competitor blocks, and assert exact membership/user/assignment/idempotency/generation/audit outcomes |
| Operations guide named the wrong helper security mode                           | Valid documentation parity defect under §21.1 and the exact helper-catalog criterion          | Corrected `current_user_is_member(uuid)` to `SECURITY INVOKER` and documented the complete canonical helper manifest                                                                             | Repository contract parses the marked documentation table and compares every helper identity/security mode to the fixed M2R.1 policy                                                           |

Qualification covers typed policy units; missing/inactive user locks; Rust and database cleanup
bounds; the application/RLS cleanup-equivalence matrix; exact batch limits, PostgreSQL-time
boundaries, lineage retention, plans, and multi-connection `SKIP LOCKED`; exact-key replacement
behind more than 1,000 expired records; locked-row platform and organization cleanup; email
refresh/admission, locked ambiguous-email rejection, and OAuth/suspension races;
promotion/removal implicit revocation; both forced commit orders for assignment creation racing
with target promotion, removal, and suspension; duplicate and concurrent project-role
create/change/remove; concurrent final-Owner changes; documented helper-mode parity;
audit/generation rollback; cross-tenant/direct-DML denials; context cleanup; clean, internal
upgrade, repeated, concurrent, failed, and interrupted migration paths; exact live catalog and
readiness drift. The original 2026-09-08 acceptance passed the complete package gate. A fresh
independent-review requalification on 2026-09-09 passed the boundary checker and generated
observation comparison, all 47 focused boundary adversarial tests, `make fmt`, `make fmt-check`,
`make lint`, `make test-unit`, `make test-integration`, `make compose-smoke`,
`make generate-check`, the session-path `make test-e2e`, and `git diff --check`. The accepted
catalog remains 11 helper identities/15 historical definitions (ten invoker identities and the
sole `context_user_is_active()` definer), zero removable definitions, zero triggers, zero
production Rust routine calls, zero removed-routine grants, and 17 exact pinned catalog-reference
records with no unapproved reference. The fixed M2R.1 policy and generated observation file did
not change.

This review remediation changed no SQL migration. At this M2R.2 handoff, migrations 1–8 therefore
remained the coherent, unreleased, reset-only ADR-0016 baseline and were not frozen; M2R.3 owned
the final reset/handoff audit and migration freeze.

M2R.2 was complete at this handoff. M2R.3 parity qualification, final reset/handoff messaging,
representative query-plan review, and migration freeze were the next permitted package.
Milestone 2R and M2R.3 remained incomplete, and Milestone 3–10 work remained blocked.

### M2R.3 implementation record — complete

M2R.3 independently requalified the M2R.2 boundary and added a final-state enforcement layer
that is not derived from generated observations or the historical delete-only maximum. The source
checker now requires exactly 11 RLS-helper identities represented by 15 migration definitions,
with ten final invokers and the sole `context_user_is_active()` definer, and requires both the
trigger set and all production/test Rust SQLx user-defined-routine call sites to be empty. A
regression first demonstrates that the immutable M2R.1 maximum still recognizes an exact former
direct-helper debt site, then proves the M2R.3 layer rejects it. The same layer rejects a former
business routine, any trigger, a new helper, or count drift even if observations are regenerated.
The M2R.1 policy remains byte-for-byte unchanged with raw SHA-256
`2d66ef81a88232d615ede6d19a2853d70ccc38dd441d28e96b7cc89e19fdd6c2` and canonical checker
anchor `89005b2f899819d0865cfb67d68dffb0f1d5a2d8d6767ae0a3fd9a659bfcc89c`.

The independent catalog audit retains 11 logical helpers/15 historical definitions, zero
removable definitions, zero triggers, zero Rust routine callers, 30 final RLS policies, 45
relation privileges, six column privileges, 22 routine ACL changes, and 120 user-column
attributes. The final structural catalog has 63 relation/index objects and 48 `pg_index` rows:
the increase of one over the M2R.2 observation is the normalized verified-email lookup index.
Every helper body, policy expression, owner, grant, forced-RLS attribute, removed signature, and
unexpected object remains independently readiness-checked.

Representative PostgreSQL 18 plans were evaluated with analyzed scale fixtures and normal planner
settings. A 50,000-email precondition selected a sequential scan and removed 49,999 rows by
filter, so migration 3 now adds
`github_verified_emails_normalized_email(normalized_email,user_id)`; the resulting admission plan
uses that index only, then `users_pkey` and `github_identities_pkey`. Migration 7's existing
`project_role_assignments_membership_cleanup` now orders
`(organization_id,organization_membership_id,project_id,id)`, matching the query's equality
prefix and `(project_id,id)` lock order without a Sort node. Automated unforced scale plans also
select `sessions_cleanup`, both idempotency expiry indexes, both exact-scope idempotency unique
indexes, both row-lock primary keys, the partial Owner index, membership lookup, and current-user
project-access indexes. The complete PostgreSQL parity/concurrency/isolation suite passes with
these assertions, and every exact current migration prefix 1–7 upgrades to version 8.

The final rewritten baseline is frozen by exact filename plus raw SHA-384:

| Version | Filename                                                    | SHA-384                                                                                            |
| ------- | ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| 1       | `00000000000001_identity_tenant_foundation.sql`             | `127611e3d2c0f085ab380de5c00c1ab8c1cbb937754026b951e09b441e7ce7c56220f439707f27f99c4df2f85c8e2efb` |
| 2       | `00000000000002_rls_context_and_runtime_grants.sql`         | `9d86200c98bae16e33737c87d1fbace0c10202b31ef9fdb9259cd482a69edef356b96e0f91b13dbd1b1f3937141ca924` |
| 3       | `00000000000003_github_oauth_identity.sql`                  | `228df0179c7877702b0a99e8c59f3dd402da6f3660d8b2af12b5bf36a2ffe6dad502d375710a170c9032581927346a4e` |
| 4       | `00000000000004_server_side_sessions.sql`                   | `b0a34003aebf1b85c18e1e9cefa55bccc4d9e3a98c2735fe9d468f79647ce5d7c035ad85930c122ec84f40c754a2f3c5` |
| 5       | `00000000000005_retain_session_rotation_lineage.sql`        | `d93e0d369bcee0cf829a85536ef61d5e0bdd2e20ceece19b36309453f421a9cf66fcd1466c48051406fea59a58125675` |
| 6       | `00000000000006_organization_membership_administration.sql` | `fdf9fcd6c29334c7ac29aa8210f431a2f50c54b0751f5c8197edd951bc4716ffb3edc41f9e903da57520e9d224a4cf3e` |
| 7       | `00000000000007_project_roles_authorization_kernel.sql`     | `6aa1e5a8ca16e96321a10eaa02435b9faf350d97b48a28b726f4f0cbb8a854c4a35cb7440c115b8a21e4b8906abe74ec` |
| 8       | `00000000000008_tenant_rls_safe_projections.sql`            | `7b908264e2d2c2992e8e33f17af216506236dd566c67248a63ab54197a8ca70192266397d2eea1c78b5381743be225dc` |

`tooling/checks/migration-freeze.mjs` runs in `make lint`; unit regressions cover a one-byte
mutation, rename, version substitution, removal, duplicate version/name entries (including a
real filesystem symlink and malformed filename alias), swapped/alternate/inline executable Rust
bindings, and permitted migration 9 addition. Its failure message directs authors to a new
forward migration numbered 9 or later. No subsequent correction may rewrite versions 1–8 or
change which bytes the binary executes for those versions.

The initial 2026-09-09 handoff recorded the product-owner confirmation that no legacy Linex
database was deployed and chose ordinary SQLx checksum/readiness failure over a special
abandoned-history classifier. Independent review correctly found that this did not satisfy the
package's already-approved actionable-reset criterion: it made an exact disposable 83647b5
history indistinguishable from corruption. The remediation does not add an upgrade or repair
path. Instead, `PostgresMigrator` now acquires SQLx's database advisory lock, reads migration
history before any application, and compares it with an independently pinned 83647b5 SHA-384
manifest. Only a contiguous successful prefix that diverges from the current baseline receives
the internal `abandoned_migration_history` classification and CLI guidance to the scoped reset
documentation. Empty/current prefixes proceed. Gaps, reordered or failed rows, mixed/current-old
checksums, corruption, and newer histories continue into SQLx's generic `migration_failed` path.
Readiness retains the exact public 503 `{"status":"not_ready"}` response for every incompatible
history, and `_sqlx_migrations` must never be edited by an operator.

The four review findings remain recorded with explicit closure evidence:

| Finding                                           | Requirement                                                                                   | Implementation change                                                                                                                    | Lowest-useful regression test                                                                                                                 | Verification target                                             | Result                                          |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ----------------------------------------------- |
| Actionable abandoned-history handling was missing | M2R.3 completion criterion at line 425; ADR-0016 reset-only rewrite; generic public readiness | Lock-protected preflight with independently pinned 83647b5 checksums; scoped CLI reset guidance only for an exact divergent valid prefix | Rust classifier matrix plus PostgreSQL exact-prefix, post-lock observation, concurrent rejection, unchanged-history, CLI, and readiness cases | `make test-unit`, `make test-integration`, `make compose-smoke` | Pass: all three targets completed on 2026-09-09 |
| Freeze did not bind the executable migrator       | AGENTS.md immutable baseline; PostgreSQL boundary checklist                                   | Freeze checker now validates each frozen filename, version, constant include, migration type, and executable source expression           | Repository fixtures swap sources, redirect an include, and inline SQL                                                                         | `make lint`, `make test-unit`, `make test-integration`          | Pass: all three targets completed on 2026-09-09 |
| Symlink aliases were invisible                    | Documented duplicate/malformed-alias guarantee                                                | Migration-like non-regular directory entries now fail before hashing                                                                     | Real temporary-filesystem symlink alias fixture                                                                                               | `make lint`, `make test-unit`                                   | Pass: both targets completed on 2026-09-09      |
| Active local-stack M2R gate text remained stale   | M2R.3 documentation handoff and truthful M3 gate status                                       | Active guide introduction updated; repository documentation checker excludes only explicit historical records                            | Positive repository scan plus stale-active and historical-record fixtures                                                                     | `make lint`, `make test-unit`                                   | Pass: both targets completed on 2026-09-09      |

The final 2026-09-09 verification after the clean bootstrap passed the direct boundary and
migration-freeze checkers, their repository regressions, `make fmt`, `make fmt-check`,
`make lint`, `make test-unit`, `make test-integration`, `make compose-smoke`, and
`git diff --check`. `make generate-check` was not repeated because no OpenAPI or generated-client
input changed; no Svelte file changed, so the Svelte autofixer and `make test-e2e` were not
triggered.

The 2026-09-09 review remediation reran the same required command set. The combined unit and
integration targets exercised exact abandoned/current prefixes, gaps, reordered classifier
input, failed rows, old/current mixtures, newer history, advisory-lock observation, concurrent
migrators, unchanged history after rejection, scoped CLI advice, and the exact public readiness
response. The freeze and handoff repository regressions ran through both `make lint` and
`make test-unit`; Compose proved the clean migration/startup path. No OpenAPI/generated-client or
Svelte input changed, so generation and browser/Svelte-only workflows were not triggered.

Residual database-boundary risk remains deliberately narrow: the sole recursion-breaking definer
helper and the trusted migration owner still require review, and PostgreSQL plan selection can
change with materially different data distributions. Exact helper/readiness checks, least
privilege, adversarial boundary tests, and representative unforced plans cover those risks at the
M2R gate; later production-scale qualification remains owned by its scheduled milestones.

The 2026-09-09 read-only reset inventory resolved exactly:

- containers: `linex-dev-manager-1`, `linex-dev-manager-migrate-1`,
  `linex-dev-postgres-bootstrap-1`, `linex-dev-fake-github-1`,
  `linex-dev-fake-codex-1`, `linex-dev-fake-hetzner-1`, `linex-dev-fake-plane-1`,
  `linex-dev-postgres-1`, `linex-dev-github-oauth-fake-1`,
  `linex-dev-object-store-init-1`, `linex-dev-object-store-1`, and
  `linex-dev-manager-ui-1`;
- networks: `linex-dev_database`, `linex-dev_edge`, `linex-dev_github-oauth`,
  `linex-dev_github-oauth-browser`, `linex-dev_providers`, and `linex-dev_storage`;
- volumes: `linex-dev_cargo-git`, `linex-dev_cargo-registry`, `linex-dev_cargo-target`,
  `linex-dev_object-store-data`, `linex-dev_postgres-data`,
  `linex-dev_ui-package-node-modules`, `linex-dev_ui-root-node-modules`, and
  `linex-dev_ui-sveltekit`; and
- the 40 KiB `.local/compose` directory with generated files
  `secrets/database_migration_url`, `secrets/database_runtime_url`,
  `secrets/github_oauth_client_secret`, `secrets/postgres_migration_password`,
  `secrets/postgres_operator_password`, `secrets/postgres_runtime_password`,
  `secrets/s3_access_key`, and `secrets/s3_secret_key`; their contents were not read.

After explicit product-owner confirmation, `CONFIRM=reset-linex-dev make reset-local` removed
only that inventory and an independent postcondition found no matching container, network,
volume, or `.local/compose` directory. `make dev` then recreated the stack from a blank volume:
readiness returned exact HTTP 200 `{"status":"ready"}`, `_sqlx_migrations` contained exactly eight
successful ordered rows for versions 1–8 with version 8 current, and the clean live catalog
reported 11 routines (ten invokers and the sole definer), zero ordinary/event triggers, 30
policies, 45 relation privileges, six column privileges, 63 relation/index objects, 48 indexes,
and 120 user-column attributes. `linex_runtime` owned no object and retained no superuser, login,
database/role creation, replication, or RLS-bypass attribute. `make stop` then stopped the clean
stack while preserving its new volumes and generated credentials.

The original M2R.3 qualification evidence and the independent review finding both remain in this
record. With every closure-table target and the full required command set passing again, M2R.3
and Milestone 2R are complete and Milestone 3 is unblocked under the package order below.
Migrations 1–8 remain permanently frozen; every later SQL correction is a new forward migration
numbered 9 or later.

## Milestone 3 — Projects and connections

| Package                                                                   | Relevant spec            | Dependencies      | Concrete deliverables                                                                                                                                                                                                                | Required tests                                                                                                             | Completion criteria                                                                                                                  | Security implications                                                                                                                    |
| ------------------------------------------------------------------------- | ------------------------ | ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| **M3.1 Provider ports, fakes, and conformance harness**                   | §§5.2, 6.6, 25.3, 30, 32 | M1.2, M1.5, M2R.3 | Neutral ports for Ticket/Git/Compute/Agent/ObjectStore; raw metadata envelope; deterministic fakes; shared contract-suite harness and API-version diagnostics                                                                        | Port conformance for pagination, rate limits, denial, duplicates, out-of-order events, missing resources                   | Core/application code imports no provider payload/SDK types and every adapter can run the same contract suite                        | Normalization treats all provider data as untrusted; raw payload access stays restricted                                                 |
| **M3.2 Plane organization connections**                                   | §§8.1, 9.1, 9.4, 15.1    | M2R.3, M3.1       | Fixed-origin Plane adapter; encrypted API-key versions; work-item API usage; workspace/project discovery; health and shared DB-coordinated limiter                                                                                   | Header/origin/path contract; encryption/no-readback; pagination/rate/reset; SSRF and health failures                       | Owners can add/test/remove connections; Operators see only allowed project health metadata                                           | Never accept arbitrary Plane origins or expose shared API/webhook secrets; rate state is replica-safe                                    |
| **M3.3 GitHub App installations and repository discovery**                | §§4.1, 8.1, 10.1, 32     | M2R.3, M3.1       | App config/API version; installation ownership/repository mapping; least-permission health checks; installation/repository removal invalidation                                                                                      | Manifest/permission and token-scope contracts; additive-field tolerance; removal/denial/rate cases                         | Owners can connect selected-repository installations and unavailable permissions block readiness clearly                             | OAuth and App credentials remain separate; installation tokens are short-lived, repo-scoped, unpersisted                                 |
| **M3.4 Project mappings and lifecycle**                                   | §§3, 6.7, 8.2, 8.5       | M3.2–M3.3         | Project/mapping schema; Rust-owned draft/enabled/disabled/deleting transitions; unique enabled Plane tuple; GitHub multi-project routing identity; typed-name logical deletion with immediate denial and seven-day recovery skeleton | Lifecycle/optimistic-delete/restore tests; concurrent enable uniqueness; active-task remap guards; routing ambiguity tests | Projects cannot enable, remap, delete, or restore unless invariants hold; logical deletion immediately blocks scheduling/reads       | Mapping constraints prevent duplicate automation; provider IDs are scoped to their connection/installation; physical purge remains M9.6a |
| **M3.5 Immutable project settings and validation**                        | §§6.7, 8.3–8.4, 18       | M3.4              | Revision heads/history; inherit/override resolution; all v1 settings, bounds and script syntax; ETag/`If-Match`; task-pin interface                                                                                                  | Resolution tables; concurrent revision conflict; bounds/UTF-8/script validation; old-revision retention                    | Editing appends a normalized revision, never overwrites history, and returns deterministic effective settings                        | Secret grants are references, not embedded values; stale updates cannot silently weaken policy                                           |
| **M3.6 Setup wizard, provider readiness, and Plane labels/webhook setup** | §§8.1–8.4, 9.1, 9.3, 19  | M3.2–M3.5         | Organization/project setup flows; Codex/machine placeholders as explicit incomplete gates; per-project opaque callback; one-time webhook-secret submission; fixed-label creation/manual instructions; readiness reasons              | Role/UI flows; secret no-readback; missing label/permission; incomplete setup; WCAG smoke                                  | A project enables only after every currently available dependency validates and missing later-milestone dependencies remain explicit | Callback identifiers are unguessable; Operators cannot retrieve Plane API keys; setup errors do not leak tenants/secrets                 |

### M3.1 implementation record — complete

M3.1 implements the five application-owned provider ports in
`crates/application/src/ports/providers/`, UUIDv7 connection/effect identifiers,
bounded normalized values, separate metadata and typed safe failures. Ticket and
Git discovery/collaboration use scoped continuations; comments, compute actions,
agent invocations and private object operations retain stable Linex effect and
observed provider identities, including explicit uncertain outcomes. Compute uses
sealed platform authority, separate from tenant/execution routing. Agent claims
have no conversion to independently observed Git facts or authoritative state.

`tests/contract/providers/` contains isolated behavioral implementations of every
port, configurable fixture data/controls, five reusable async suites accepting
independent fixture factories, and five deliberately broken adapters. The normal
`make test-unit` target runs the suites, alternate IDs/unknown versions/SHA-256 Git
fixtures, non-idempotent behavior, adversarial harness detection, bounded-value,
compile-fail and captured-log canary tests. The fakes are test support only, with
no production export, selector, feature, endpoint or network access. Existing
OAuth identity behavior and its production fake rejection remain intact; Compose
health stubs remain availability-only and VersityGW remains infrastructure smoke.

The [provider development guide](development/provider-contracts.md) maps each
operation to M3.2/M3.3/M3.6/M4.2/M6/M7/M8/M9 consumers, documents normalization,
diagnostic bounds/access, repeat/uncertainty semantics, fixture reuse, and every
acceptance case to named tests and verification targets. `make lint` and normal
repository tests retain exact dependency/unknown-crate/cycle/reverse-edge checks,
add provider-payload and production-test-import rejection, and continue enforcing
the frozen PostgreSQL boundary. SHA-256 is an already pinned dependency, added
only to application's dev dependencies for independent object-content assertions;
the workspace still has the same five product crates. No new ADR or security
boundary is introduced under ADR-0003/0001/0002/0007/0016.

Migrations 1–8 remain permanently frozen; no forward migration, SQL, database
authority/observation file, OpenAPI, UI, deployment or network input changes.
M3.2+ workflows and M4.7 walking-skeleton acceptance remain deferred.
The 2026-10-23 handoff passed every applicable gate:

| Command (run through the root Nix shell except Git)                                                                                            | Actual result                                                                                                                             |
| ---------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `cargo test -p linex-application --test provider_contracts --test provider_value_bounds --locked`                                              | Pass: 13 conformance/adversarial/factory tests and one value-bound test                                                                   |
| `cargo test -p linex-manager --test provider_diagnostic_safety --locked`                                                                       | Pass: captured-log/format/error-chain canaries                                                                                            |
| `node --test tests/repository/rust-boundaries.test.mjs tests/repository/postgres-boundary.test.mjs tests/repository/migration-freeze.test.mjs` | Pass: all 88 focused repository tests                                                                                                     |
| `make fmt`                                                                                                                                     | Pass                                                                                                                                      |
| `make lint`                                                                                                                                    | Pass: exact policy/freeze checks, workspace check, Clippy with warnings denied, ESLint and zero Svelte errors/warnings                    |
| `make test-unit`                                                                                                                               | Pass: workspace library/integration/doc tests, including four new compile failures; all 135 repository tests                              |
| `make check-versions check-license check-targets check-secrets`                                                                                | Pass: pinned tools/269 Cargo package provenance and licenses, exact target policy, six canary regressions, Git-history and worktree scans |
| `make compose-smoke-failure`                                                                                                                   | Pass: bounded injected failure detected its synthetic canary and cleaned the exact isolated project                                       |
| `git diff --check`                                                                                                                             | Pass                                                                                                                                      |

The focused commands are spelled out with `nix-shell --run` in the development
guide. No required check was unavailable. SQL/persistence, startup/network,
OpenAPI/generated-client and Svelte inputs did not change, so database integration,
normal Compose smoke, generation and browser gates were not additionally triggered.
Live-provider qualification remains explicit and deferred. M3.1 is complete;
its library results do not accept a downstream workflow or the walking skeleton.

The implementation self-review retained these closure links:

| Finding                                                                                                            | Implementation                                                                                              | Regression test                                                                                             | Verification target/result |
| ------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- | -------------------------- |
| A human-only compute context would not support later trusted application jobs                                      | Sealed `ComputeContext`, global-admin conversion, crate-private Manager construction                        | Tenant-to-compute compile failure and organization-scoped admin rejection in `compute_provider_conformance` | `make test-unit`: pass     |
| Stable receipts must not imply native idempotency, and an uncertain create must not be retried to discover success | Explicit deduplication observations; independent compute-action, invocation, comment and exact-object reads | `non_idempotent_providers_do_not_promise_exactly_once_effects` plus all five conformance suites             | `make test-unit`: pass     |
| Fixture-supplied observations must not return foreign resource content                                             | Ticket/collaboration binding validation before returning normalized observations                            | Foreign-observation `InvalidData` cases in `ticket_provider_conformance` and `git_provider_conformance`     | `make test-unit`: pass     |

### M3.2 implementation record — complete

M3.2 implements Owner Plane connection management, workspace-scoped discovery,
safe version-bound health, and work-item read/list support. The application owns
typed connection authority, current credential checkout, retry/lifecycle policy,
durable bounded checks and limiter policy; the Plane adapter owns fixed-origin
HTTP and normalization; PostgreSQL owns forced-RLS state, immutable envelopes
and observations, leases/fences and atomic shared admission. The generated API
and Owner screen include add/inspect/test/discover/remove, safe errors,
optimistic concurrency, idempotency, keyboard/axe and tenant-switch guards.

[ADR-0017](adr/0017-plane-connections-and-encryption-prerequisite.md) records
implementation choices within the approved specification without claiming
separate owner approval. M3.2 delivers the minimum reusable AES-256-GCM/keyring
prerequisite now. M5.1 retains resumable administrative rotation, CAS
re-encryption, retirement and backup-age proof; it must reuse this envelope.
SQL changes are exclusively `00000000000009_plane_connections.sql`. Migrations
1–8 and the fixed ADR-0016 authority remain unchanged. Exact schema-9
column/constraint/index/ACL/policy/readiness checks extend the existing catalog;
there is no new routine, trigger or RLS-helper exception.

The [connection guide](development/plane-connections.md) and M3.2 traceability
matrix map scope, protocol sources, configuration, bounds and acceptance tests.
The TLS adapter runs the factored M3.1 Ticket read/list subset through an
independent factory/oracle, while all existing full conformance and adversarial
tests remain. Full Ticket effect conformance is not claimed. The PostgreSQL
harness includes the real-session/application/AEAD/RLS HTTP vertical test; its
provider fixture remains test-only. Browser cases use the generated client with
mocked HTTP responses and retain explicit coverage limits.

Implementation self-review findings and closure evidence:

| Finding                                                                                 | Implementation                                                                             | Regression                                                                               | Verification                              |
| --------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- | ----------------------------------------- |
| Discovery list query fields initially generated as path parameters                      | Explicit `IntoParams(Query)`                                                               | `plane_contract_is_write_only_query_scoped_and_conditionally_mutated`                    | `make test-unit`, `make generate-check`   |
| Empty pre-migration database initially stopped liveness during key-reference inspection | Check references at startup only after schema qualification; readiness always fails closed | Empty-schema liveness/readiness integration scenario and vertical missing-key probe      | `make test-integration`                   |
| New UUID checks had to reject nil/non-version UUIDs rather than accept SQL NULL         | `IS NOT DISTINCT FROM 7` on new internal ID columns                                        | Exact schema-9 constraint contract and existing UUID negative coverage                   | `make test-integration`                   |
| Operation kind changes must conflict under one endpoint’s idempotency key               | Shared `connection.check` scope and normalized kind/workspace/revision/reason fingerprint  | `plane_connection_vertical_contract` kind-substitution conflict                          | `make test-integration`                   |
| Encoded provider key echoes must never become resource names                            | Reject raw and parsed JSON credential echoes                                               | `redirects_denial_missing_throttle_malformed_oversized_and_key_echo_are_safe`            | `make test-unit`                          |
| Revoked Owner checks must stop safely and release pending-operation capacity            | Fresh checkout denial and current-authority poll cancellation with forbidden audit         | `delayed_connection_authority_requires_a_current_active_owner`, `postgres_m3_2_contract` | `make test-unit`, `make test-integration` |

M3.2 is complete as of 2026-10-26. The final root-Nix-shell runs passed
`make fmt`, `make lint`, `make test-unit`, `make test-integration`,
`make compose-smoke`, `make generate`, `make generate-check`, `make test-e2e`,
`make check-versions`, `make check-license`, `make check-targets`,
`make check-secrets`, and `make compose-smoke-failure`; `git diff --check` passed.
All four changed Svelte components passed the required autofixer with no issues
or suggestions. The unit target includes seven actual-adapter TLS cases, every
existing provider conformance/adversarial case and 135 repository-policy cases.
Integration includes clean and every supported prefix upgrade, exact schema-9
catalog/ACL/helper checks, separate-pool concurrency, 2,000-row indexed query
plans, final-attempt expiry, terminal throttle retry metadata, expired-key
replacement, and a database-wide raw/hex secret-canary scan after the real
HTTP/application/AEAD/RLS vertical contract. The full 19-case browser suite
passed; one earlier run timed out in the existing multi-page administration
case while other Compose checks ran, then passed without changing that case.
No required check was skipped and no M3.2 acceptance gap remains. Live-provider
qualification was not run; it remains explicit and optional.

M3.4–M3.6 and the remainder of Milestone 3 remain incomplete. Project
mapping/lifecycle, settings, setup/labels/webhooks, identity commands, general
orchestration and administrative encryption rotation retain their assigned
packages. The project-authorized health port has no organization-level Operator
permission or fabricated project mapping. Live-provider qualification remains
explicit and optional.

### M3.3 implementation record — complete

[ADR-0018](adr/0018-github-app-installation-connections.md) records separate App
consent, actor-administered selected repositories, one-repository operation tokens
and verified lifecycle invalidation. [The App guide](development/github-app.md)
links the reviewed official protocol and exact public manifest. App credentials
are independent of identity-only human OAuth. REST requests pin `2026-03-10`.

Owners can connect, refresh, inspect and logically remove installations and
browse revision-bound repository pages. Platform administration uses separate
organization-scoped routes and a reason on every protected request. Consent uses
PKCE S256, random state and an encrypted single-use browser proof bound to the
actor, organization, connection, operation and normalized audit reason. The
callback claims before provider I/O, redirects to a fixed clean UI origin and
never forwards provider code/state or changes the human session.

Discovery verifies the current numeric GitHub actor, configured App, selected
installation and actor repository administration authority. Complete successful
snapshots append selection/permission history and invalidate missing mappings;
partial or failed discovery cannot publish an empty selection. Metadata health
mints exactly one repository token with Metadata read only, validates returned
scope/permissions/lifetime, and reports actionable missing grants, archived,
disabled, denied, removed, throttled and unsupported-response states. Repository
initialization is a separate optional observation: a configured default-branch
name cannot prove a commit exists. Metadata-only checks leave initialization
unknown and health `unchecked`; only explicit observations establish `ready` or
`empty`. Token and secret echoes in normalized values or diagnostic headers cannot cross
the provider boundary, including unused refresh-token echoes.

Forward migration **10** adds forced-RLS mappings, encrypted protocol operations,
immutable observations, fenced health execution, exact idempotency, separate
App-user/verified-installation budgets, verified locators and lifecycle audits.
Forward migration **11** adds the webhook ingress bucket kind to the existing
public rate-limit constraint. The current schema version is **11**; deploy both
forward migrations with `manager migrate` before starting the new Manager.
Migrations **1–9 are unchanged** and independently frozen, including executable
bindings. Startup pins the exact new schema, grants, policies, constraints and
indexes. No new routine, business trigger or ADR-0016 helper change is present;
production Rust contains no user-defined routine call.

Signed lifecycle ingress is independent of human OAuth. Before reading the body,
shared PostgreSQL admission limits each trusted client IP to 600 requests per
fixed ten-minute window, including unsigned requests and signed replays. It
returns `429` with `Retry-After` on exhaustion and fails closed with `503` when
admission persistence is unavailable. It verifies raw HMAC, JSON content type,
identifiers and exact installation routing before bounded
explicit tenant invalidation. Removal/suspension fences delayed results even in
a suspended organization. Exact removed repositories are invalidated while other
selected repositories remain usable. Duplicate deliveries are idempotent and
changed hashes fail closed. Positive/reordered events cannot restore readiness.
Registered collaboration events are authenticated and acknowledged without
starting M8 ingestion or effects.

The shared Svelte view supports Owner and audited Admin access, safe GitHub
consent navigation, metadata/configuration states, cursor-aware reloads,
repository permission checks, confirmation before removal and clean completion.
Every scoped asynchronous step captures organization and route generation and
rechecks them after each await. Duplicate labels include stable IDs, including
repository IDs above JavaScript's safe-integer range. All eight changed Svelte
components pass the required autofixer; browser coverage retains keyboard and
accessibility checks.

| Acceptance / review case                                                                                                                                                                | Concrete evidence                                                                                                                                                                        | Verification target                       |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| Config separation, exact manifest/URLs, App/actor/install spoofing, bounded complete discovery, token subsets/lifetime, additive fields, denial/rate/removal and credential echoes      | Sixteen actual App TLS/HMAC contracts under `app::tests`, plus existing OAuth contracts; fixed production origins, independent RS256 verification and no production fake selector        | `make test-unit`                          |
| Applicable shared Git reads preserve independent scope/ref/request/API-version observations                                                                                             | `git_read::repository_read` invoked by M3.1 and the real App inspection future; alternate IDs/branch/versions and `shared_git_read_contract_rejects_changed_scope_reference_and_version` | `make test-unit`                          |
| Real runtime-role isolation, fresh authority, pending-proof consumption/expiry, replica races, guessed-installation budget denial, removal/dedupe/suspended-org audits                  | `postgres_m3_3_contract`, with the five earlier PostgreSQL entry points and every exact upgrade prefix through 9                                                                         | `make test-integration`                   |
| Owner revoked while a provider response is delayed; stale result cannot make a repository ready                                                                                         | `revoked_owner_during_provider_response` changes membership through the real tenancy port, then observes fenced cancellation through another Owner                                       | `make test-integration`                   |
| Bounded indexed reads and typed installation keys                                                                                                                                       | Real 1,000-repository snapshot/keyset plan; production routing-query plan requires both App and installation index conditions; canonical-ID negatives                                    | `make test-integration`, `make test-unit` |
| Real browser/session/RBAC/encryption/API/SQL path, exact IDs, cookie/audit-reason tampering, idempotency/CSRF/input failures, health and removal                                        | `git_connection_vertical_contract`; disposable-owner scan of every row in plaintext/bytea form for the authorization-code canary                                                         | `make test-integration`                   |
| Signed ingress has its own authentication; API errors and generated schemas match actual routes                                                                                         | `github_lifecycle_http`, `github_contract_separates_signed_ingress_and_browser_authority_and_keeps_numeric_ids_exact`, deterministic generated client                                    | `make test-unit`, `make generate-check`   |
| Delayed reads/mutations/CSRF/polls/completion cannot update or navigate a switched tenant/route; revocation clears loaded data; unavailable metadata differs from empty/config-disabled | Twenty-two GitHub browser cases, keyboard/a11y and exact discriminator checks in `github-connections.spec.ts`; full isolated browser suite                                               | `make test-e2e`                           |

Self-review corrections have the following implementation, regression and
verification evidence:

| Finding                                                                                              | Implementation                                                                                                                     | Regression / target                                                                                                                                                                                |
| ---------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Draft manifest URLs did not match implemented routes                                                 | `docs/development/github-app-manifest.json` uses the real webhook, callback and organization chooser                               | `exact_app_manifest_matches_reviewed_permissions_and_events`; `make test-unit`                                                                                                                     |
| Shared fake reads lost API-version observations                                                      | `tests/contract/providers/fake.rs` preserves configured read metadata; the shared read suite uses independent oracles              | `shared_git_read_contract_rejects_changed_scope_reference_and_version` and alternate-factory conformance; `make test-unit`                                                                         |
| Diagnostic headers or unused refresh-token echoes could leave the adapter                            | `crates/provider-github/src/app/mod.rs` sanitizes known credentials across successful and failed requests and rejects echoed names | `credential_echoes_in_success_and_error_diagnostic_headers_never_cross_the_port`, `unused_refresh_tokens_cannot_escape_through_later_metadata_or_repository_names`; `make test-unit`               |
| A text cast prevented an installation-key index condition                                            | `crates/persistence-postgres/src/github_connections/lifecycle.rs` binds sealed canonical bigint identities                         | `LifecyclePlan` explains the exact production query and requires both index conditions; `postgres_m3_3_contract`; `make test-integration`                                                          |
| Signed webhook documentation incorrectly inherited browser CSRF                                      | `crates/manager/src/openapi.rs` applies CSRF only to authenticated browser mutations                                               | `github_contract_separates_signed_ingress_and_browser_authority_and_keeps_numeric_ids_exact`; `make test-unit generate-check`                                                                      |
| Revoked or unavailable UI metadata could leave stale data or misleading empty/configuration feedback | `GitHubConnections.svelte` clears forbidden scope and distinguishes unavailable, empty and unconfigured states                     | `Current-scope revocation clears previously loaded data and management controls`, `A failed metadata read does not claim an empty installation list or missing App configuration`; `make test-e2e` |

M3.3 is complete as of 2026-10-26. Root-Nix-shell runs passed `make fmt`,
`make lint`, `make test-unit`, `make test-integration`, `make compose-smoke`,
`make compose-smoke-failure`, `make generate`, `make generate-check`,
`make test-e2e`, `make check-versions`, `make check-license`, `make check-targets`
and `make check-secrets`; `git diff --check` passed. All eight changed Svelte
components passed the required autofixer without issues or suggestions. Unit
checks include sixteen App TLS/HMAC contracts, the existing OAuth contracts,
shared provider conformance and 136 repository-policy tests. Integration ran all
six PostgreSQL contracts, both real Manager connection verticals, clean and every
supported prefix upgrade through 9, exact catalog/RLS/helper/freeze checks,
delayed authority/removal fencing, indexed plans and all-row credential-canary
scans. The full isolated browser suite includes twenty-two GitHub cases.
No required check was skipped and no M3.3 acceptance gap remains. Live-provider
tests remain optional and were not run. No M3.4–M3.6, project setup or M8
collaboration workflow is included.

#### Review qualification update — 2026-10-28

Both external review findings are resolved. Webhook admission is implemented in
`github_lifecycle::admission` with independent App-only state; HTTP regressions
cover unsigned bodies, signed replays, shared admission across routers,
untrusted forwarding headers and unavailable persistence. The
`postgres_m2_2_contract` exercises the same budget across two runtime pools and
checks separate client/OAuth budgets. Migration 11 changes no grants, RLS policy,
routine, helper, trigger or frozen migration.

Repository inspection now carries a separate optional initialization observation.
The real TLS fixture returns an empty repository with `default_branch: "main"`
and zero size; the adapter leaves initialization unknown. Application policy and
check-outcome regressions independently cover unknown, empty and initialized
repositories. No additional provider permission or endpoint is introduced. The
[traceability correction map](requirements-traceability.md#m33-review-corrections)
links both findings to implementation, regression and verification targets.

Root-Nix-shell reruns passed focused application, webhook HTTP and provider tests,
`make fmt`, `make lint`, `make test-unit`, `make test-integration`,
`make compose-smoke`, `make generate` and `make generate-check`;
`git diff --check` passed. Unit coverage includes 17 App unit/protocol tests and
136 repository-policy tests. Integration includes clean installation, upgrades
from every prefix through version 10, exact catalog/RLS checks and both real
Manager connection verticals. The synthetic newer-schema negative fixture now
uses version 12. Compose verified schema 11, startup/readiness and persistence.
These review fixes change no Svelte component; the earlier browser/autofixer
qualification above remains the UI evidence. Commit-preparation checks also
passed `make check-versions`, `make check-license`, `make check-targets` and
`make check-secrets`, including Git-history and working-tree scans. Optional
live-provider tests were not run.

### M3.4 implementation record — complete

M3.4 extends the existing project identity root in place under
[ADR-0019](adr/0019-project-mappings-and-logical-lifecycle.md). Forward migration
**12** is the only SQL addition; migrations **1–11 are unchanged and frozen**.
Manager compatibility now requires schema 12. No business routine, trigger or
additional RLS helper was introduced. The exact catalog has 36 forced-RLS product
tables and 72 policies; the eleven ADR-0016 helper identities remain unchanged.

Rust owns the lifecycle, fresh permission checks, revision comparison, normalized
names, current provider-selection policy and readiness blockers. Composite keys
bind both selected resources to the organization/connection and Plane discovery/
workspace. A deferred lifecycle binding and partial unique index enforce one
enabled project per Plane tuple. Multiple projects may share a GitHub repository;
repository-only routing is always rejected, and later consumers must resolve a
persisted project/task/branch/PR identity. Bounded production keyset queries have
unforced representative-scale plan assertions.

Owner/Operator configuration and Owner/Admin creation/deletion/recovery have
separate authority contracts. Administrative requests require an explicit
organization and an audited reason. Public handlers provide stable errors,
non-enumerating mismatched IDs, exact decimal GitHub IDs, ETags and conditional
mutations. Creation idempotency includes normalized input and audit meaning;
expired exact-key replacement is independent of backlog cleanup. Viewer DTOs
expose only operational metadata. Generated OpenAPI and TypeScript client are
current and deterministic.

Typed-name logical deletion atomically appends audit and immutable lifecycle
records, advances grant generation and immediately fences ordinary project/role
reads. PostgreSQL-observed time governs the exact seven-day recovery window;
restore returns disabled and preserves revocation/cancellation. Dormant role
assignments remain subject to membership revocation. Scoped administrators may
recover a suspended organization's project but cannot enable work there. Shared
organization connections are preserved.

The Svelte UI supplies safe resource selection, exact stable discriminators,
keyset reload after creation, enable blockers, disable confirmation, typed deletion
and known-ID recovery. Every asynchronous operation checks captured organization
and route generation, including after CSRF acquisition and before navigation.
Twelve project browser cases cover keyboard/axe, mobile layout, permissions,
conditional writes, pagination and delayed reads/mutations/route changes. All nine
changed Svelte components passed the official autofixer without diagnostics.

Settings/scripts (M3.5), Plane setup (M3.6), Codex health, machine selection and
secret validation remain explicit enable blockers. M4 must replace the explicit
pre-task work interlock with an authoritative locked nonterminal query and consume
the persisted cancellation barriers. M5 must bind grants to project generation.
These seams have policy tests; this package adds no task, worker, job, outbox,
provider side effect, secret-value access or physical purge. Purge remains M9.6a.

Root-Nix-shell verification passed `make fmt`, `make fmt-check`, `make lint`,
`make test-unit` (including 137 repository-policy tests), `make test-integration`,
`make test-e2e` (54 browser cases, including twelve project cases), `make build-ui`,
`make compose-smoke`, `make compose-smoke-failure`, `make generate`,
`make generate-check`, `make check-versions`, `make check-license`,
`make check-targets` and `make check-secrets`. `git diff --check` passed for tracked
and newly added files. PostgreSQL qualification includes clean install, every
upgrade prefix through schema 11, seven aggregate runtime-role contracts, both
real Manager provider verticals and the project HTTP extension. Catalog, grants,
RLS, constraints, migration freeze and unchanged helper/routine boundaries passed.
Compose verified schema 12, startup/readiness, persistence, bounded failure
diagnostics and exact cleanup. All 54 browser cases passed with retries disabled;
an earlier run encountered an intermittent SSR 500 in an existing GitHub test,
and the unchanged-source rerun retained UI-server diagnostics without errors.
Optional live-provider tests were not run. M3.5–M3.6 and the remainder of
Milestone 3 remain incomplete. The
[correction/evidence map](requirements-traceability.md#m34-review-corrections)
tracks implementation, regression and verification for each review finding.

### M3.5 implementation record — complete (2026-10-29)

M3.5 implements immutable project settings under
[ADR-0020](adr/0020-immutable-project-settings.md) and the
[settings guide](development/project-settings.md). SQL changes are confined to
forward migration **13**, `00000000000013_immutable_project_settings.sql`.
Migrations **1–12 remain byte-for-byte unchanged**; the freeze checker now pins
migrations 1–13 explicitly; later SQL corrections require 14 or higher. Manager compatibility requires schema 13, including 38
forced-RLS product tables and 74 policies. The eleven ADR-0016 helper identities
remain unchanged, with no business trigger or production routine caller.

The Rust model covers all v1 fields, explicit inheritance, normalized complete
replacement documents, immutable defaults/effective values, and requested model
and reasoning settings without pretending discovery succeeded. The product owner
approved deployment-configured 1–7,200-second timeout bounds on 2026-10-29. The
bounded Bash parser validates syntax without executing commands or expansions.
The project aggregate lock and revision protect settings, mappings and lifecycle
together; mapping changes append a settings snapshot once a head exists. Audit
contains safe revision/reference metadata only.

Owner/Operator configuration and separate reasoned, scoped administrator routes
supply current/history reads, numeric revisions, strong ETags, required If-Match,
412 conflicts, bounded cursor history and stable extractor errors. The generated
client drives the complete Svelte editor, including inherited/effective previews,
field feedback, conflict-preserved edits and immutable history. Every async UI
completion checks organization and route generation, including CSRF acquisition.

The application pin/reference contract retains exact resolution for ordinary
retry/revision and selects a fresh eligible head for initial/restart. M4 owns the
authorized task transaction, locking and actual task/execution foreign keys; this
package adds none of those tables. M5.4 must verify referenced grants/versions and
the current project grant generation. Plane setup, Codex health, machine and
secret prerequisites remain explicit blockers; no public input can make them
healthy. M3.6 and Milestone 3 remain incomplete.

M3.5 is complete. Verification uses the root Nix shell. The following gates
passed, including final unit and integration reruns after the test-helper refactor:

| Gate                                               | Evidence                                                                                                                                                                                                                                                                                                   |
| -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Focused tests and `make test-unit`                 | Domain resolution/boundaries/strict inheritance, task pins, parser non-execution, DTOs, configuration and HTTP/OpenAPI contracts; 254 Rust tests and 139 repository-policy cases passed.                                                                                                                   |
| `make test-integration`                            | Eight runtime-role PostgreSQL aggregate contracts plus real Plane/GitHub HTTP verticals; clean and every upgrade prefix through 12, RLS/grants/catalogs/helper boundaries, forced settings race, rollback, immutable history, mapping/readiness/revocation, pooled context and indexed keyset plan passed. |
| `make fmt`, `make lint`                            | Formatting, architecture/database/migration boundaries, all-target Rust check/Clippy, ESLint, strict TypeScript and Svelte check passed with zero Svelte errors or warnings.                                                                                                                               |
| Svelte autofix and `make test-e2e`                 | All six changed components passed the official Svelte 5.56.10 autofixer with no issues or suggestions. All 72 isolated Chromium cases passed, including 16 settings cases, keyboard/axe/mobile and delayed organization/route/CSRF response guards. Retries remained disabled.                             |
| `make generate`, `make generate-check`             | Generated OpenAPI/client reviewed; existing operations and schemas are structurally unchanged and the settings contract is additive. Deterministic two-run drift checks passed.                                                                                                                            |
| `make compose-smoke`, `make compose-smoke-failure` | Schema-13 migration/readiness, hot reload/HMR, private storage, availability fakes, proxy, persistence and exact cleanup passed; bounded failure/canary detection and cleanup passed.                                                                                                                      |
| Supply chain and final review                      | `make check-versions`, `make check-license`, `make check-targets`, `make check-secrets` and `git diff --check` passed. Tracked and untracked files were reviewed; migrations 1–12 were compared byte-for-byte to HEAD. The disposable catalog fixture was removed by verified identity.                    |

Review runs found and fixed strict inheritance extra-field acceptance, stale
schema/catalog expectations, and an oversized database test helper. One initial
full browser run passed 71/72 cases: existing `auth.spec.ts:510` returned SSR 500
on initial navigation. Its cause was not established before cleanup; the harness
now retains bounded UI server diagnostics on failure. A standalone full rerun
passed all 72 cases without retries. No M3.5 acceptance criterion remains
unverified; optional live-provider qualification was not run and remains outside
this fake-backed package.

The [M3.5 correction map](requirements-traceability.md#m35-acceptance-and-review-corrections)
links each implementation finding to its regression and verification target.

### M3.6 implementation record — complete

M3.6 is complete on 2026-10-29. The [acceptance map](development/m3-6-plan.md),
[setup guide](development/project-setup.md) and
[ADR-0021](adr/0021-project-setup-readiness-and-webhook-verification.md) describe
its implementation and owner-approved dual-format setup verification/503 boundary.
SQL changes are confined to forward migration **14**,
`00000000000014_project_setup_readiness.sql`. Migrations **1–13 remain
byte-for-byte unchanged**. The freeze manifest now pins migrations 1–14 and their
executable Rust bindings; further SQL corrections require migration 15 or later.
Manager compatibility requires schema 14: 49 forced-RLS product tables and 99
policies. The eleven ADR-0016 helper identities and safety attributes remain
unchanged; there are no business triggers or production routine callers.

Organization and project setup reuse existing connections, mappings and immutable
settings. Owners manage organization connections; assigned Operators configure
only authorized projects, without access to shared API keys. Platform
administration remains separate, scoped, reasoned and audited. Plane label/state
catalogs, required labels and GitHub repository/branch/commit/permissions/rulesets
are independently observed. Manual fallback identifies exact label names and
stable state IDs. Durable intents, shared resource coordination, current actor
admission and fenced leases preserve uncertain effects across replicas and
restarts. Expired idempotency replacement is independent of backlog cleanup.

A random project callback locator is routing only. The existing AEAD/keyring
protects write-only, immutable webhook secret versions. Replacement advances the
aggregate revision and invalidates older observations. Raw-byte HMAC verification
supports legacy and v2 Plane events, records only safe current-generation delivery
metadata, and always returns **503 until M4.2 implements durable ingestion**.
The UI explains authenticated observation versus ingestion and instructs users
to disable the webhook after testing. No successful acknowledgement discards work.

Rust composes current, version-bound observations with existing readiness gates.
The UI offers partial-setup continuation, durable-operation recovery, deliberate
conflict refresh, stable discriminators and guarded asynchronous completion.
Codex health, authoritative machine availability, secret verification and Plane
ingestion remain explicit blockers; this package cannot enable a project.
Classic branch-protection signature policy remains explicitly unknown under the
approved GitHub App grant; M8 must enforce compatibility before execution effects.
No task orchestration, general queue, credential or infrastructure control is
partially implemented here.

Verification ran through the root Nix shell. All required gates passed:

| Gate                                               | Evidence                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Focused tests and `make test-unit`                 | Readiness/invalidation/later-blocker matrices, setup lifecycle and effects, reusable Plane/Git contracts, TLS pagination/denial/uncertainty/token/branch/rules adversarial cases, AEAD, HTTP/OpenAPI and extractor contracts passed. All Rust unit/doc suites and 140 repository-policy tests passed.                                                                                                                                    |
| `make test-integration`                            | Nine runtime-role PostgreSQL entry points and real-session provider/setup HTTP verticals passed. Clean and every-prefix upgrade paths, exact schema/grants/RLS/helper catalog, tenant/revoked-role isolation, two-pool lease/restart/secret races, stale results, uncertain effects, audit rollback and no-readback passed. Unforced indexed plans over 1,000 synthetic rows and exact-key replacement behind 1,001 expired rows passed. |
| `make fmt`, `make fmt-check`, `make lint`          | Formatting, frozen migrations, independent fixed-authority PostgreSQL boundary, architecture/pins, all-target Rust check/Clippy, ESLint, strict TypeScript and Svelte check passed with zero Svelte errors or warnings.                                                                                                                                                                                                                  |
| Svelte autofix, `make test-e2e`, `make build-ui`   | All six changed components passed the required Svelte 5.56.10 autofixer. The full isolated Chromium suite passed with retries disabled, including Owner/Operator/Admin, manual setup, pending-operation recovery, conflict, keyboard/axe/mobile and ten delayed read/secret/CSRF/start/poll route/tenant cases. The production UI build passed.                                                                                          |
| `make generate`, `make generate-check`             | Canonical OpenAPI and generated TypeScript client were reviewed; deterministic two-run drift verification passed. Contracts enforce bounded metadata, write-only input, mutation conditions, separate admin reason and no successful ingestion response.                                                                                                                                                                                 |
| `make compose-smoke`, `make compose-smoke-failure` | Schema-14 migration/readiness, hot reload/HMR, private S3, availability fakes, proxy and persistence passed. Failure canary detection and exact-project cleanup passed.                                                                                                                                                                                                                                                                  |
| Supply chain and final review                      | `make check-versions`, `make check-license`, `make check-targets`, `make check-secrets` and `git diff --check` passed. Tracked and untracked changes were reviewed, spec and migrations 1–13 were compared to HEAD, and the task-owned catalog container was removed by verified identity.                                                                                                                                               |

Qualification findings included inaccessible list semantics, delayed reads of
destroyed derived state, route insertion incorrectly needing forbidden route
read access, a disabled recovery action, stale schema/HTTP fixture expectations
and a missing documented validation response. Each correction has implementation,
regression coverage and a verification target in the
[M3.6 traceability map](requirements-traceability.md#m36-setup-acceptance-and-regression-map).
Full affected gates passed after corrections; assertions, permissions and retry
policy were not weakened. Optional live-provider qualification was not run.
No M3.6 acceptance criterion remains unverified. This completion record begins
no Milestone 4 implementation.

## Milestone 4 — Tasks and durable orchestration

| Package                                                       | Relevant spec                                       | Dependencies     | Concrete deliverables                                                                                                                                                                                                                                                                                                                                                                                                                       | Required tests                                                                                                                                                                                                                                                                                                                                  | Completion criteria                                                                                                                                                                                                                                                                                                                      | Security implications                                                                                                                                                                                         |
| ------------------------------------------------------------- | --------------------------------------------------- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M4.1 Task, execution, event, command, and delivery schema** | §§6.7, 11, 17; ADR-0001                             | M1.4, M3.4–M3.5  | Relational workflow schema implementing ADR-0001's immutable execution definition/snapshots, append-only events/assignments/final results, fenced runtime projection, task revision, uniqueness/idempotency, and correction/supersession model                                                                                                                                                                                              | Clean/upgrade migration, constraint, concurrency, immutable-update-denial, projection-reconstruction, one-nonterminal-execution, and terminal-result uniqueness tests                                                                                                                                                                           | Schema expresses invariants without authorization/state JSON blobs, supports 10k retained tasks, and never relies on a mutable projection as sole history                                                                                                                                                                                | Direct tenant ownership, immutable facts, append-only corrections, CAS revisions, and fences prevent cross-tenant ambiguity, evidence tampering, and stale result acceptance                                  |
| **M4.2 Plane webhook ingestion and eligibility**              | §§9.1–9.3, 18, 24                                   | M3.2, M3.6, M4.1 | Raw-byte HMAC verification; generic failures; size/rate limits; delivery dedupe/normalization; async ack; eligibility evaluator and atomic one-task creation                                                                                                                                                                                                                                                                                | Signature timing/bytes; malformed/delete/minimal payload; duplicate/out-of-order concurrency; all eligibility cases                                                                                                                                                                                                                             | Valid eligible trigger creates exactly one queued task; invalid requests cause no provider effect or tenant leak                                                                                                                                                                                                                         | Verify before parse; untrusted text never authorizes; connection/work-item uniqueness is the final race guard                                                                                                 |
| **M4.3 Task state machine and application commands**          | §§5.2, 9.3, 10.4, 11                                | M2.4, M4.1–M4.2  | Enumerated lifecycle plus scheduling status; explicit transitions/guards; retry/restart/cancel/start intents; actor/origin records; stale/no-op policy                                                                                                                                                                                                                                                                                      | Exhaustive transition tables; property tests; stale revision/fence; authority revocation; Plane human-change cases                                                                                                                                                                                                                              | Invalid transitions stop effects and yield stable diagnostics; task/event/job/outbox changes are atomic                                                                                                                                                                                                                                  | No AI/provider/worker status directly mutates task state; high-impact commands reauthorize on execution                                                                                                       |
| **M4.4 Durable jobs, leases, and fencing**                    | §§5.3, 11, 17, 21.3                                 | M4.1, M4.3       | Versioned job payloads; transactional claims; DB-time leases/renewal; monotonic fencing; backoff/dead-letter; graceful shutdown/recovery                                                                                                                                                                                                                                                                                                    | Multi-process claim; lease expiry/stale result; crash/restart; no transaction across external calls                                                                                                                                                                                                                                             | Any replica can process work once authoritatively; stale workers/jobs cannot commit late success                                                                                                                                                                                                                                         | Every job has org context; fencing protects cancellation/replacement and tenant boundaries                                                                                                                    |
| **M4.5 Transactional outbox and incremental reconciliation**  | §§5.2, 9.3, 17, 22                                  | M3.1, M4.3–M4.4  | Atomic effect intents; effect keys/attempts/results; retry classification; admin reasoned retry/discard; five-minute cursor reconciliation framework                                                                                                                                                                                                                                                                                        | Crash after intent; duplicate success; rate/denial/dead-letter; concurrent reconcilers                                                                                                                                                                                                                                                          | Domain state distinguishes authoritative result from sync pending/failed and effects converge after crashes                                                                                                                                                                                                                              | Provider side effects are reauthorized where required; raw error/payload storage is restricted/redacted                                                                                                       |
| **M4.6 Task APIs, timeline, and live updates**                | §§4.4, 18–19                                        | M2.5, M4.1–M4.5  | Cursor task lists; safe detail/timeline projections; allowed actions; operation resources; SSE replay/heartbeat/backpressure/resync; notification seam                                                                                                                                                                                                                                                                                      | Role/tenant projections; cursor tampering/limits; SSE reconnect/Last-Event-ID/revocation; 409/412 semantics                                                                                                                                                                                                                                     | Viewer and Developer experiences expose exactly their allowed fields and streams survive replica changes                                                                                                                                                                                                                                 | Streams reauthorize and disconnect on membership changes; no artifact URLs/private filters cross org switches                                                                                                 |
| **M4.7 Fake-backed end-to-end walking skeleton**              | §§5.2–5.3, 6.6, 9.1–9.3, 10.4, 11, 17–18, 25.2–25.5 | M3.1, M4.1–M4.6  | A production-path vertical slice: signed fake Plane delivery → normalized event/task → leased fake Compute/Agent execution → independent deterministic verification → fake Git branch/SHA/PR → current synthetic human approval and authorized merge command → fake Git-confirmed merge → transactional completion and Plane outbox effect → timeline/SSE; one `make test-walking-skeleton` entry point; deterministic fixtures/fault seams | Clean-database happy path; real tenant/RBAC/RLS and merge guard; duplicate/out-of-order delivery; crash after each durable intent and before each fake effect; stale execution fence; false agent claim versus verifier; transient provider retry; two competing Manager claimers; SSE disconnect/replay; production rejects every fake adapter | From a clean database, the task reaches review only after confirmed fake branch/PR truth and reaches completion only after current approval/authorization and confirmed fake merge; the run needs no network credential, retains no process-local correctness state, and later adapters replace fakes without domain/application changes | Fakes never bypass authorization, verification, queues, leases, fencing, merge guards, or outbox behavior; only synthetic non-secret data is used and production startup fails closed if any fake is selected |

### M4.1 implementation record — complete

M4.1 is complete on 2026-11-04. The [acceptance map](development/m4-1-plan.md),
[storage guide](development/task-execution-persistence.md) and
[ADR-0022](adr/0022-workflow-persistence-foundation.md) describe the implementation.
**SQL changed:** the only new migration is **15**,
`00000000000015_task_execution_foundation.sql`. Migrations **1–14 and their
executable bindings remain unchanged**. The completed freeze now includes 15;
subsequent SQL changes require migration 16 or later. Manager compatibility
requires schema 15: 62 forced-RLS product tables and 130 policies. The eleven
ADR-0016 helpers and fixed policy remain unchanged; no business routine, trigger
or production Rust routine caller was added.

Tasks retain lifetime-unique scoped Plane identity, separate lifecycle/scheduling
and revisions. Project remapping now checks authoritative nonterminal tasks under
the shared project lock. Execution definitions and snapshots are insert-once;
events, typed stages, assignment epochs, terminal results and corrections are
append-only. Narrow Rust-owned transactions check current authority, task/runtime
revisions and fencing, atomically append facts and audit, and update only current
projections. Deferred aggregate references and unique indexes independently enforce
complete aggregates, one live execution and one terminal result. Reconstruction
replays immutable history and rejects inconsistent projections or missing facts.
Retry/restart creates new attempts and preserves previous settings, retention,
inputs and results. Initial readiness may continue within its original attempt.

Immutable delivery and command identities preserve scope, source/version and
attribution. Unknown provider versions remain unknown and delivery-bound. The
Manager fingerprints all normalized effect/attribution inputs using canonical
versioned material. Viewer-safe status and source reads use distinct grants;
revocation and deletion are rechecked. Platform reads remain separately scoped,
reasoned and audited. Runtime has no history updates or workflow deletes.

Verification ran through the root Nix shell. All required gates passed:

| Gate                                               | Evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Narrow tests and `make test-unit`                  | Domain replay/scheduling/fence cases and application input, pin, command-fingerprint and complete role matrices passed. All workspace Rust unit/doc suites and 141 repository-policy tests passed.                                                                                                                                                                                                                                                                                                 |
| `make test-integration`                            | Ten runtime-role contract entry points and existing real-session Manager verticals passed. Clean and every supported prefix 1–14, exact catalog/grants/RLS, pooled context isolation, concurrent duplicate/live/terminal writes, stale revision/fence/assignment rejection, late-fault rollback, immutable history/corrections, role/deletion fences and real remap guards passed. Unforced indexed plans over 10,000 retained tasks and related histories plus second-pool reconstruction passed. |
| `make fmt`, `make fmt-check`, `make lint`          | Formatting, architecture/pins, migration freeze, fixed PostgreSQL boundary, all-target Rust check/Clippy, ESLint, strict TypeScript and Svelte checks passed.                                                                                                                                                                                                                                                                                                                                      |
| `make compose-smoke`, `make compose-smoke-failure` | Schema-15 migration/readiness, hot reload/HMR, private S3, availability fakes, proxy and persistence passed. Bounded failure canary detection and exact-project cleanup passed.                                                                                                                                                                                                                                                                                                                    |
| Supply chain and final review                      | `make check-versions`, `make check-license`, `make check-targets`, `make check-secrets` and `git diff --check` passed. Tracked and untracked files were reviewed; spec and frozen migrations were compared to HEAD. The disposable catalog container was removed after checking its exact name and task label.                                                                                                                                                                                     |

Qualification findings and corrections map to implementation, regression and
verification in the [M4.1 traceability map](requirements-traceability.md#m41-workflow-persistence-acceptance-and-review-map).
Full affected gates passed after corrections. No required check or acceptance
criterion remains unverified. API/client inputs and UI paths did not change, so
generation, UI build, Svelte autofix and browser gates were not applicable.
Live-provider qualification remains optional and was not run.

This is a persistence foundation. M4.2–M4.7 retain ingestion/eligibility, full task
transition policy, operational jobs/leases, outboxes, task transport/UI and walking
skeleton. The Plane callback still returns 503, and Codex, machine, secret and
ingestion readiness blockers remain explicit. Credential, worker/capability,
artifact and validator references remain unavailable until their owning packages
provide real authority and constraints. No provider effect or worker execution is
enabled by these storage contracts.

### M4.1 review correction — complete

The external review identified two gaps in the initial schema-15 qualification:
connection-wide delivery uniqueness prevented the same GitHub delivery from
being referenced by multiple authorized projects, and administrative task reads
omitted the task identity from audit metadata. The
[review traceability map](requirements-traceability.md#m41-workflow-persistence-acceptance-and-review-map)
links each finding to implementation, regression and verification.

**SQL changed:** forward migration **16**,
`00000000000016_shared_provider_deliveries.sql`, implements
[ADR-0023](adr/0023-shared-provider-delivery-identity.md). Migrations 1–15 and
their executable bindings remain unchanged. The connection-level identity ledger
is unreadable by runtime and immutable; project delivery references keep their
original ownership and IDs. Exact metadata foreign keys reject conflicting shared
identity. Admin read audits now include the safe task UUID alongside project,
actor, tenant, reason, correlation and database UTC time. Current compatibility
is schema 16 with 63 forced-RLS product tables and 131 policies; the eleven
approved helpers remain unchanged. The completed freeze includes migration 16
and its executable binding; subsequent SQL requires migration 17 or later.

Both P2 findings are resolved. Verification ran through the root Nix shell:

| Gate                                                        | Result and evidence                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ----------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Focused `postgres_m4_1_contract`                            | Passed in the isolated TLS harness: shared-connection/project routing, concurrent inserts/replay, changed event/API/source-version/digest conflicts, rollback of an orphan identity, local command reference binding, ledger SELECT/UPDATE/DELETE denial, Viewer/revocation/foreign scope and existing-data upgrade preservation. Two distinct admin task reads retain exact safe target metadata, actor, tenant/project, reason, correlation and UTC time; audit failure still prevents a response. |
| `make test-integration`                                     | Passed all ten contract entry points and existing real-session Manager verticals. Clean and every supported upgrade prefix 1–15, exact catalog/grants/RLS/helpers, two pools, constraints, immutable history, project guards and unforced 10,000-task plans passed on schema 16.                                                                                                                                                                                                                     |
| `make fmt`, `make fmt-check`, `make lint`, `make test-unit` | Passed formatting, frozen bytes/bindings, independent fixed PostgreSQL boundary, all-target Rust check/Clippy, UI checks, workspace Rust unit/doc suites and 142 repository-policy tests.                                                                                                                                                                                                                                                                                                            |
| `make compose-smoke`, `make compose-smoke-failure`          | Passed schema-16 migration/readiness and existing stack security/lifecycle checks; bounded failure canary detection and exact-project cleanup passed.                                                                                                                                                                                                                                                                                                                                                |
| Supply chain and handoff                                    | `make check-versions`, `make check-license`, `make check-targets`, `make check-secrets` and `git diff --check` passed. Tracked/untracked files and frozen migration bindings were reviewed. The temporary catalog container was removed after checking its exact name and task label.                                                                                                                                                                                                                |

Qualification exposed PostgreSQL's SELECT requirement for a named conflict
target. The ledger insert now suppresses conflicts without a target; both unique
constraints contain the connection/delivery key. Actual runtime inserts and
private-ledger privilege tests prove this works without granting reads. The
expanded two-project fixture also scopes deletion assertions to the deleted
project and retains the adapter's existing invalid-input classification for an
invisible command delivery. Full affected gates passed after these corrections.
No required check remains unverified. This correction changes no API/client or
UI input; generation and browser gates remain inapplicable. Live-provider tests
remain optional and were not run. M4.2–M4.7 and later authority boundaries remain
as recorded above.

### M4.2 implementation record — complete 2026-11-23

[ADR-0024](adr/0024-plane-delivery-ingestion.md) and the
[development and operator contract](development/plane-delivery-ingestion.md)
describe the new path. Migration 17 adds project-scoped intake and a bounded
leased queue over ADR-0023's immutable delivery identity. The Manager
acknowledges after the restricted object write and final acceptance commit,
then independently reads current Plane state before the task transaction.
The task transaction pins settings and appends its initial event and audit.
Setup observations and later credential, machine and secret gates remain in
force. M4.3–M4.7 retain lifecycle, the general orchestration framework, task
APIs and the walking skeleton.

Migration 17 applies forward from schema 16 and joins the migration freeze.
An unforced runtime-role plan used the `plane_ingestion_queue_due` index on a
disposable 10,000-row queue. The Manager uses JIT-off runtime sessions to keep
cold policy execution within the request budget. The integration harness runs
all ten database contracts sequentially with a separate deadline for each.

The focused verifier, eligibility, S3 protocol and signed HTTP tests passed.
The two changed Svelte components passed the autofixer, and 38 focused browser
cases covered setup, settings, accessibility and delayed route responses.
The root Nix shell run passed `make fmt`, `make lint`, `make test-unit`,
`make test-integration`, `make compose-smoke`, `make compose-smoke-failure`,
`make test-e2e`, `make generate`, `make generate-check`, `make check-versions`,
`make check-license`, `make check-targets` and `make check-secrets`.
`git diff --check` passed. The PostgreSQL run covered clean
and every-prefix upgrades, all ten database contracts and both real HTTP
verticals. The Compose smoke also verified proxy routing and callback locator
confidentiality in Manager and Traefik logs. Provider checks used synthetic
fixtures. See the [M4.2 acceptance map](requirements-traceability.md#m42-plane-ingestion-acceptance).

### M4.3 implementation record — complete 2026-11-23

The [task transition contract](development/task-transitions.md) documents the
Rust reducer, application command capabilities, and atomic PostgreSQL writes.
[ADR-0025](adr/0025-task-transition-intents.md) and forward migration 18 define
the durable transition intents and verified PR observations. Migration 18
applies forward from schema 17. Migrations 1–17 and their executable bindings
were preserved, and the completed freeze includes migration 18.

The focused Rust and PostgreSQL checks passed the transition matrices,
command replay and rollback, role revocation, retry and restart pins,
cancellation fencing, Plane trigger removal, and project lifecycle cases.
The unforced plans used scoped indexes on the 10,000-task fixture, including
the new intent and PR observation relations. Compose smoke qualified schema 18,
startup and private service boundaries. The full integration run passed
all eleven PostgreSQL contracts and both HTTP verticals. It qualified clean
and every-prefix upgrades, exact catalogs, runtime-role isolation and TLS.
The root Nix shell checks passed `make fmt`, `make lint`, `make test-unit`,
`make test-integration`, `make compose-smoke`, `make check-versions`,
`make check-license`, `make check-targets`, `make check-secrets`, and
`git diff --check`. Provider behavior used synthetic fixtures. The intent
ledger is the handoff to the M4.4 and M4.5 consumers.

### M4.4 implementation record — complete 2026-11-23

[ADR-0026](adr/0026-durable-task-jobs.md) and forward migration 19 bind internal
transition intents to durable scoped jobs. Schema-18 intents are backfilled
with their original identity, issuing revision and availability. The
[task job contract](development/task-jobs.md) details scoped dispatch, leased
finalization, lock order, shutdown and the M4.5 outbox handoff.

The Manager consumes exact cleanup obligations for the current worker-free
schema. Independent synthetic preparation and execution facts exercise the
normal transition entry point. Credential, machine, and secret readiness gates
continue to govern scheduling. Worker and provider effects remain in their
owning packages.

Root Nix checks passed `make fmt`, `make lint`, `make test-unit`,
`make test-integration`, `make compose-smoke`, and `git diff --check`.
The integration target ran all twelve PostgreSQL contracts and both HTTP
verticals. The M4.4 contract covered a populated schema-18 upgrade and
unforced plans, independent pools, process death and takeover, expiry after
lock waits, retry exhaustion, unsupported versions, delayed authority and
lifecycle barriers, execution replacement, and late rollback. Shutdown
qualification covered stopping claim intake, a bounded drain, and lease-based
takeover. The exact runtime catalog and ADR-0016 routine and trigger boundary
passed.

The SQL change is forward migration 19. Migrations 1–18 and their executable
bindings were preserved. Migration 19 and its executable binding now join the
freeze. Later SQL corrections require migration 20 or later.

### M4.5 implementation record — complete 2026-11-23

[ADR-0027](adr/0027-transactional-provider-outbox.md) and forward migration 20
define the transactional outbox and first reconciliation feed. The [provider
outbox contract](development/provider-outbox.md) records the effect vocabulary,
crash and transaction boundaries, authorization, audit, and later consumers.
The verified-completion Plane comment went through the existing ticket port
against an independent synthetic provider without native deduplication.
Production retains safe dispositions for unsupported work. Live Plane
status synchronization and GitHub merge delivery remain with M8.

The focused PostgreSQL contract passed populated schema-19 backfill, process
death before delivery and after provider acceptance, exact replay, stale
finalization after lock waits, audited operator recovery, and bounded checkpoint
takeover and replay. The unforced runtime plans exercised 10,000 retained
effects. The full integration run passed thirteen PostgreSQL contracts and two
HTTP verticals, including clean and every-prefix upgrades, exact catalogs,
forced runtime-role RLS, and the independent ADR-0016 routine and trigger
boundary. The readiness Manager was stopped before shared fixtures ran.

Root Nix checks passed `make fmt`, `make lint`, `make test-unit`,
`make test-integration`, `make compose-smoke`, and `git diff --check`.
The SQL change is forward migration 20. Migrations 1–19 and their executable
bindings were preserved. Migration 20 and its binding now join the freeze.
Later SQL corrections require migration 21 or later.

### M4.6 implementation record — complete

[ADR-0028](adr/0028-task-api-and-replay.md) and the [task API
contract](development/task-api.md) record the task query and replay decisions.
Forward migration 21 adds safe metadata, keyset indexes, and an atomic,
forced-RLS completion-health projection. It also adds the scoped GitHub
binding, eleven task-scoped browser refresh policies, and the refresh audit
action. Retained metadata without a qualified observation remains unknown.
Migrations 1–21 and their executable bindings are frozen.

The Manager wires task lists, operational and Developer detail and timeline,
reasoned administrator routes, all six task commands, operation reads, and SSE
to scoped browser sessions and PostgreSQL. Eligibility-dependent commands
require a recent independently verified Plane observation. A retry with
potential branch history requires trusted Git ancestry evidence. The leased
Plane reader can renew expiry independently of display metadata ordering,
including for responses without a provider timestamp. After a webhook secret
rotation, the reader can still observe lifecycle changes for an existing task
while current setup proof is required to qualify browser commands.
[ADR-0029](adr/0029-plane-task-eligibility-observations.md)

Migration 21 includes the qualifying setup timestamp in each retained Plane
eligibility proof. Both the action projection and command acceptance check
its existing five-minute window alongside ticket freshness. The HTTP contract
covers those independent expiry cases. [ADR-0030](adr/0030-task-eligibility-setup-freshness.md)

The setup admission transaction also records the latest operation number on
the project. A signed Plane observation retains the operation number that
qualified it. The command path compares the two numbers, so a newly queued
setup operation invalidates earlier proofs immediately across pools.
[ADR-0031](adr/0031-task-eligibility-setup-operation.md)

Migration 21 backfills the project-scoped GitHub binding from the latest
retained setup and matching repository. Each admitted setup records the
current binding. Verified GitHub catalog changes invalidate affected bindings
in the same transaction. The browser command path uses the scoped record to
deny readiness-dependent actions immediately. The two-pool regression preserves
Continue after an unrelated removal. After the selected repository is removed,
the rejection includes `409 project_not_ready`, the current task revision and
the Cancel action. [ADR-0032](adr/0032-task-github-binding-invalidation.md)

Browser command acceptance checks the current GitHub binding and persisted
Plane eligibility when an application caller supplies a verified ticket.
The retained-branch Retry contract supplies trusted ancestry independently
and checks the pinned settings, retained lineage, and exact replay across pools.

The integration suite runs a browser command contract on verified workflow
fixtures, checks the corresponding jobs and lineage, and rereads applied,
failed and superseded operations through a separate Manager pool. It tests
pagination across tied creation times and priority bands with an insert
from another pool between pages. It also reads completion sync health through
REST and SSE as a Viewer while a separate runtime pool commits a delivery
failure. The task contract records the remaining qualification and M4.7 and
M9 ownership.

The HTTP contract faults the final audit write for Start and Cancel,
compares the full task write set before and after failure, and reuses the
command keys to prove the successful path commits jobs and provider effects.

The administrator HTTP contract exercises the separate detail, command,
operation and stream paths and checks that a changed audit reason conflicts
with an existing idempotency key. Runtime-role tests verify that operation
reads audit the exact operation and withhold the result if auditing fails.

The task HTTP vertical verifies that normalized filters resume across replicas
and that a cursor fails when moved to another filter, tenant or administrator
audience. It captures Manager request logs and checks that private task
inputs stay out of logs, errors and resync frames.

The stream rechecks replay lag before delivering buffered frames. The HTTP
vertical covers an overrun with an unread initial snapshot and an overrun
mid-page with a buffered event. It removes a project assignment on one Manager
and checks that the existing Viewer stream closes on another Manager. A
reconnect with the last authorized position returns `404 not_found`.

Committed notification candidates have the same identity across pools.
The integration contract removes a recipient's project role through one
pool and denies the next candidate read on the other using the earlier grant.

`make fmt`, `make lint`, `make test-unit`, `make generate-check`, and
`git diff --check` passed. `make compose-smoke` passed migration 21 and
startup readiness. Schema 21 has 76 forced-RLS tables and 211 policies.
The full `make test-integration` run passed all fourteen PostgreSQL contracts
and both Manager HTTP verticals. It covered clean and every-prefix upgrades,
populated schema-20 data, exact catalogs and grants, runtime RLS, and unforced
query plans. The rate-reservation fixture gives each of its twelve contenders
a connection across its two independent pools. The setup fixture has a seven-minute
window for its original checks plus the three refresh scenarios. The independent
ADR-0016 boundary and migration freeze checks passed through `make lint`.

The product owner approved a task-scoped Plane credential path for
idle-task eligibility refresh. Manager rechecks the original session and
current project authority before checkout and again before command acceptance.
The HTTP contract verifies the existing shared rate limit, a durable ineligible
verdict, substituted resource rejection, and a session revoked after the adapter's
last check. It accepts a correctly scoped refresh and reads the operation and
replays the receipt through another Manager pool. The PostgreSQL fixture verifies
the admission audit and the live-session, role, and task-revision gates.
[ADR-0033](adr/0033-browser-task-plane-eligibility-refresh.md)
Retry with potential retained branch history depends on the trusted Git
ancestry producer owned by M8.2 and M8.5a. M4.7 consumes the committed task,
command, job, outbox, and stream contracts.

### M4.7 implementation record — complete

`make test-walking-skeleton` runs a credential-free Manager HTTP and PostgreSQL
vertical from signed Plane intake through verified merge, delivered Plane
completion and Viewer replay across independent pools. The scenario uses real
eligibility, job leases, execution fences, merge authorization, outbox admission
and completion transactions. Its provider and environment fixtures cover
restarts before effects, false agent success, lost accepted replies, an atomic
rollback, scoped operator recovery and production fake exclusion. The
PostgreSQL CI job runs the same target. [Scenario and evidence map](development/walking-skeleton.md)

Forward migration 22 binds effect dispatch by kind and distinguishes a Git merge
action receipt from a Plane comment receipt. The populated schema-21 regression
preserves retained effect identity, disposition and scheduling. The freeze
manifest covers migrations 1–22 and their executable bindings. [ADR-0034](adr/0034-leased-merge-effect-admission.md)

Qualification passed two clean walking-skeleton runs, the full PostgreSQL and
Manager HTTP integration suite, Compose startup and bounded failure, formatting,
lint, unit and repository checks, and the applicable pin, license and secret
scans.

The review correction adds forward migration 23 for the publication send marker
and the exact-task Manager read of pinned merge settings. The freeze covers
versions 1–23 and their executable bindings. The correction
adds regression scenarios for changed heads and targets, pending checks,
throttled reads, a crash after merge send admission, and a late publication
commit after job takeover. [Review evidence](requirements-traceability.md#m47-merge-and-publication-review-fixes)

Later packages retain live worker/agent execution, Git publication, the live
merge consumer and direct merge reconciliation (M8.6), Plane lifecycle writeback
(M8.7), and the task UI. M10.1 expands the skeleton to the full §25.5 matrix.

## Milestone 5 — Credentials and secrets

| Package                                                        | Relevant spec       | Dependencies     | Concrete deliverables                                                                                                                                                    | Required tests                                                                                                  | Completion criteria                                                                                              | Security implications                                                                                         |
| -------------------------------------------------------------- | ------------------- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| **M5.1 Application encryption and key lifecycle**              | §§15.1, 21.1, 23–24 | M1.3–M1.4, M2R.3 | Approved AEAD abstraction; tenant/record/type/version AAD; immutable ciphertext versions; keyring startup validation; resumable CAS rotation and retirement verification | Round-trip/tamper/wrong-AAD; missing-key readiness; concurrent rotation; metadata-only audit/leak scan          | Recoverable secrets use versioned authenticated encryption and no referenced key can disappear unnoticed         | Master keys remain deployment-only, mounted where possible and backed up separately from ciphertext           |
| **M5.2 Codex API-key and device-login connection flows**       | §§8.1, 13.1, 15.1   | M5.1, M4.4       | One active credential invariant; one-time API-key test; leased device-flow attempts; durable reconnect/poll state; encrypted activation CAS; health metadata UI/API      | Owner-only/no-readback; attempt owner loss/expiry; concurrent activation; plaintext-temp cleanup                | Owners can activate exactly one type and failed replica ownership requires a safe restart                        | Temporary auth material is isolated and destroyed; Operators see metadata only; no credential in prompts/logs |
| **M5.3 Credential use, refresh generations, and rate state**   | §§13.1–13.3, 17     | M5.2, M4.4       | Pinned credential-version checkout; generation/CAS refresh; one retry on stale auth; DB-coordinated usage/reset observations; unhealthy/rate pause/resume                | [M5.3 execution credential evidence](requirements-traceability.md#m53-execution-credential-evidence)            | Concurrent executions converge on one current generation and work pauses deterministically on health/rate limits | Decrypt only after authorized assignment; losing refresh/plaintext is discarded and never logged              |
| **M5.4 Secret registry, immutable values, and project grants** | §§4.4, 6.7, 8.4, 15 | M5.1, M3.5       | Logical secret/value schemas; Owner value operations; Operator attachment; exact scopes/stages/version pinning; revoke semantics; audit metadata                         | Permission matrix; optimistic update; queued vs active revocation; invalid names/scopes; no plaintext DTO/audit | Every execution resolves explicit immutable grants; missing/revoked values pause before exposure                 | Secret existence/value cannot leak across tenants; grant/use is reauthorized at delayed effect time           |
| **M5.5 OCI credential broker**                                 | §§5.1, 15.2, 24     | M5.4             | Exact hostname/namespace grants; create/update tests; narrow Supervisor pull request/result contract; root-only temporary Docker auth cleanup                            | Wildcard/private/redirect/DNS rejection; prefix matching; auth deletion; agent read attempts                    | Approved images can be pulled without delivering registry passwords to Codex                                     | SSRF/rebinding and overbroad registry scopes are blocked; agent receives image outcome, not credentials       |
| **M5.6 Agent environment delivery and redaction policy**       | §§5.1, 15.3, 16, 19 | M5.4, M4.6       | Conservative env mapping per stage; direct-process injection contract; known-value/encoding redactor; warnings and metadata-only UI; exposure audits                     | Stage matrix; env-name validation; log/artifact/error redaction; revocation boundary; UI warning/a11y           | Values appear only in selected process environments and are absent from files/prompts/APIs/audits                | Explicitly documents residual exfiltration risk; redaction is defense in depth, never a secrecy guarantee     |

**M5.4 implementation record.** Verification is complete for forward migration 28. The [registry and execution admission contract](development/project-secrets.md) and [M5.4 verification evidence](requirements-traceability.md#m54-project-secret-evidence) record the implementation and named tests. The full PostgreSQL run passed 27 database contracts and four HTTP verticals. The isolated browser suite, unit tests, Compose smoke, walking skeleton, formatting, lint, and generated-client reproducibility checks passed.

### M5.1 implementation record — complete

Manager rotates the deployment key through a local command authenticated by an
existing Platform Administrator session. Bounded PostgreSQL transactions rekey
the three retained envelope families while preserving the credential value,
logical versions and existing pins. The database gates new writes at cutover.
Retirement requires an independent live reference check and a receipt covering
the affected backup recovery points.

[ADR-0036](adr/0036-credential-key-lifecycle.md) records the design. The SQL
change is forward migration 24. Migrations 1–23 remain frozen. Deployment and
isolated recovery follow the [key lifecycle runbook](operations/credential-key-lifecycle.md).
The [M5.1 acceptance map](requirements-traceability.md#m51-encryption-lifecycle-evidence)
links the focused PostgreSQL and Manager regressions. The full integration,
walking skeleton, Compose smoke and failure, unit, lint and formatting gates
passed in the root Nix shell.

### M5.2 implementation record — complete

Organization credential management uses one revisioned active head across
OpenAI API keys and ChatGPT subscriptions. Migration 25 adds the encrypted
versions and actor-scoped device attempts. Migrations 1–24 remain frozen.
Project configuration evaluates its Codex readiness blocker against that
same authorized active head.
[ADR-0037](adr/0037-codex-credential-connections.md) records the boundaries,
and the [Codex connection guide](development/codex-credentials.md) records
the qualified provider interface and deployment settings. The
[M5.2 acceptance map](requirements-traceability.md#m52-credential-connection-evidence)
links each regression to its verification target.

The focused and full PostgreSQL suites, Compose smoke, browser and
accessibility suites, formatting, lint, unit tests, generated API checks,
and whitespace checks passed in the root Nix shell. The Svelte autofixer
reported no diagnostics for the changed components. Device login was
qualified against the Codex CLI 0.174.0 app-server schema and exercised with
synthetic credentials and fake-backed provider contracts in CI.

### M5.3 implementation record — complete

Migration 26 keeps migrations 1–25 frozen. Credential versions are pinned at
execution creation. Manager's database port admits checkout only for the
current assignment and keeps refresh writes separate from verified task
outcomes. PostgreSQL records observations and reconciles affected queued
tasks in bounded tenant transactions. Current refresh encryption participates
in writer admission, readiness, rotation and the independent retirement
probe. Owner, Operator and audited Platform Administrator responses expose
credential health, utilization, reset and last successful use.

The [M5.3 traceability record](requirements-traceability.md#m53-execution-credential-evidence)
names the database, provider, API and startup verification targets. The
two-pool credential contract, populated schema-25 upgrade, full PostgreSQL
suite, walking skeleton, Compose smoke, formatting, lint, unit tests and
generated-client checks passed in the root Nix shell. Worker transport and
execution-only materialization are scheduled in M7.4. Queue
fairness and additional scheduling gates are scheduled in M6.2.

### M5.5 implementation record — complete

M5.5 builds on merged M5.4 from PR #23 (`cf6dd71`). The Secrets page checks
the current OCI version on explicit Owner action.
Migration 29 adds version-scoped target approvals and a check-specific RLS
policy. Migrations 1–28 remain frozen. An Administrator must supply a reason
and use the Owner-approved destination for that version. The check fences
completion against replacement, revocation, scope and authority changes.

The Supervisor contract admits a canonical image through the pinned
execution-secret repository. The native downloader pins validated public
addresses and verifies image content before a credential-free rootless
Docker load. Only the safe outcome and verified image identities are exposed.
The [verification record](requirements-traceability.md#m55-oci-broker-evidence)
lists the database, HTTP, browser and isolated runtime contracts. M6.3 owns
worker runtime provisioning. The worker route remains disabled until M6.4
provides authoritative generation and OCI-audience capability proofs.

The isolated registry contract ran the verified image in Docker and Compose
on a disposable rootless daemon with registry pulling disabled at runtime.
An unprivileged process could not read the broker's live authorization
descriptor. The contract exercised TLS name checking, a DNS change between
manifest and blob fetches, redirects, provider errors, timeout and
cancellation. Two PostgreSQL pools qualified replacement and revocation
fences, Owner authority changes, and the admission race.

Root Nix verification passed formatting, lint, unit tests, the full
PostgreSQL and HTTP integration suite, the walking skeleton, Compose smoke
and its failure contract, and OpenAPI generation and drift checks. All 107
browser cases passed across the three CI shards, including the keyboard and
accessibility check for explicit OCI testing.

### M5.6 implementation record — complete

M5.6 builds on M5.5 from PR #24 (`9cd02be`). The Supervisor contract requests
fresh admission for exactly one stage. PostgreSQL rechecks the tenant, pinned
settings, grant generation, version, assignment, and fence under the existing
locks. Environment batches are all-or-nothing. The existing metadata audit
records admission or denial. Only successful OS spawn creates a Supervisor
launch receipt. The freeze manifest now pins the merged migration 29 bytes
and executable binding. Migrations 1–29 are byte-identical to main. There is
no new SQL migration.

The trusted process adapter clears inherited environment variables and applies
an approved baseline and the stage bindings to the child. It returns only
sanitized stdout and stderr plus safe status, suppresses unsanitizable text,
and rejects sensitive artifact paths before lookup. The existing settings
warning and metadata-only projections remain the user-facing boundary.
[ADR-0042](adr/0042-stage-environment-and-output-boundary.md) records limits,
encoding behavior and residual exposure. The
[traceability record](requirements-traceability.md#m56-stage-environment-evidence)
names the verification cases.

M6.3 provisions the agent identity and Supervisor, M6.4 provides the current
generation and environment-audience capability verifier, M7.3 owns the full
stage lifecycle, and M7.5 owns durable logs, evidence and artifact plumbing.
Production worker delivery remains disabled pending M6.4.
A fenced assignment cannot obtain a fresh app-stop admission. M7.3 owns
the mandatory cleanup path when a stage is refused.

Root Nix verification passed the focused stage and HTTP contracts, formatting,
lint, unit tests, all 29 PostgreSQL contracts and four HTTP verticals, the
walking skeleton, and the migration byte and binding checks. The real Linux
child contract verified all five stages, default-none behavior, empty values,
and separation from the parent environment, process arguments, stdin, and
the project directory.

## Milestone 6 — Hetzner workers

| Package                                                                      | Relevant spec           | Dependencies          | Concrete deliverables                                                                                                                                                                                                                                                                  | Required tests                                                                                                                                                                                              | Completion criteria                                                                                                                                                                                           | Security implications                                                                                                                                                                 |
| ---------------------------------------------------------------------------- | ----------------------- | --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M6.1 Compute adapter, allowlists, availability, and pricing observations** | §§14.1, 25.3, 32        | M3.1, M4.5            | Hetzner/fake adapter; location/type/image allowlists; live-ish availability; price/currency/time records; capacity backoff and manual pause                                                                                                                                            | Adapter contracts; unavailable/rate/denial; no substitution; stale-price labeling                                                                                                                           | Selected machine is rechecked before creation and failures become typed, recoverable scheduling state                                                                                                         | Platform token stays Manager-side; user/ticket input cannot select unapproved or costlier infrastructure                                                                              |
| **M6.2 Fair durable scheduler**                                              | §§11.1, 14.2, 17, 28    | M4.3–M4.5, M5.3, M6.1 | Global/project/provider/credential gates; org round-robin, Plane priority/age, bounded boost; maintenance; claim/provision intents                                                                                                                                                     | Fairness/starvation; concurrency races; pause/resume; multi-replica claims; 100-org dataset plan                                                                                                            | No limit is exceeded and eligible work progresses fairly without process-local correctness state                                                                                                              | Every claim pins tenant/settings/credential and rechecks suspension/authorization-sensitive grants                                                                                    |
| **M6.3 Reproducible worker image and Supervisor baseline**                   | §§6.5, 14.3, 14.6, 21.2 | M1.1, M5.5            | Separate trusted Rust Supervisor; reproducible Ubuntu-derived image; pinned Codex/runtime/rootless Docker; source revision/image ID; self-check and cloud-init template                                                                                                                | Image build/rebuild reproducibility; self-check failure; forbidden path/ownership; version mismatch                                                                                                         | Only an attested expected image/protocol/runtime can report ready; image is never built from a task worker                                                                                                    | Root Supervisor remains small; agent has no sudo, host Docker socket, supervisor files, or human SSH keys                                                                             |
| **M6.4 Enrollment, worker identity, and command channel**                    | §§14.4, 17–18; ADR-0002 | M4.4, M6.3            | 256-bit single-use token hashes; server/network/generation binding; TLS enrollment; rotating generation transport identity with no unassigned tenant access; atomic short-lived execution/audience/fence capability; outbound WS; durable command ack/replay protocol                  | Replay/wrong server/source/expired/generation; token/log residue; generation-only tenant-data denial; capability audience/tenant/fence/rotation/revocation; protocol mismatch; reconnect/idempotent results | Enrollment finishes before agent work; ready workers have no task capability; only the current assignment can access its execution; fenced generations/capabilities cannot reconnect, renew, fetch, or upload | Both credentials stay root-only and out of child environments; assignment is least-authority and DB-verifiable across replicas; source checks and local deletion are defense in depth |
| **M6.5a Host identity, privilege, filesystem, and runtime isolation**        | §§5.1, 14.3, 24–25.4    | M6.3–M6.4             | Root Supervisor/unprivileged `linex-agent` boundary; root-owned control paths and narrow IPC; rootless container runtime; no sudo, host socket, human SSH key, or agent-readable Supervisor material; explicit writable mounts                                                         | Sudo/user-namespace/socket/IPC/path/permission escape attempts; malicious mount and container configuration; Supervisor identity canaries                                                                   | An adversarial repository and child container cannot cross the documented OS/runtime boundary or read trusted material                                                                                        | This is part one of parent M6.5; kernel/runtime compromise remains residual risk and any uncertain boundary failure quarantines then deletes the worker                               |
| **M6.5b Network and egress isolation**                                       | §§5.1, 14.3, 24–25.4    | M6.3–M6.4             | Host-enforced policy covering host and rootless-container traffic; exact Manager and worker-local test exceptions; metadata/link-local/loopback/private/SMTP/inbound denial; public egress; IPv6 parity or explicit disablement; DNS/redirect/rebinding controls at applicable brokers | IPv4/IPv6 matrix from host and containers; alternate metadata addresses; RFC1918/link-local/loopback/SMTP; DNS rebinding/redirect; expected Manager/local/public access                                     | Neither the agent nor its containers can reach trusted/private destinations or bypass policy through IPv6/DNS while documented public access continues                                                        | This is part two of parent M6.5; public egress intentionally permits exfiltration of credentials explicitly exposed to the agent and must remain documented                           |
| **M6.5c Resource isolation and combined containment qualification**          | §§5.1, 14.3, 24–25.4    | M6.5a–M6.5b           | Cgroup/process/fd/disk/log limits; reserved Supervisor/OS capacity; bounded hostile workload fixture exercising privilege, network, filesystem, and resource controls together; deterministic quarantine/cleanup response                                                              | CPU/memory/PID/fd/disk/log exhaustion with continuing heartbeat/cancel/cleanup; combined escape suite; reboot/cleanup failure                                                                               | Hostile workload cannot starve trusted control and the combined M6.5 boundary passes from the reproducible image; uncertainty causes deletion                                                                 | Completes parent M6.5 only with the combined suite; limit defaults and residual kernel/public-egress risks are recorded and reviewable                                                |
| **M6.6 Worker lifecycle, loss, rebuild/reuse, and billing cleanup**          | §§14.4–14.6, 17, 22     | M6.1–M6.5c            | Persisted lifecycle/actions; heartbeat thresholds; cancel/loss/quarantine/delete; same-org rebuild with fresh user data/generation; IP/volume reconciliation; hourly cutoff logic                                                                                                      | State/action idempotency; disconnect/loss; stale upload; clean-generation proof; cross-org rejection; boundary arithmetic; orphan IP cleanup                                                                | Lost/uncertain workers are fenced then deleted; only verified clean same-org rebuilds can be reused                                                                                                           | Never trust agent cleanup, cross tenant boundaries, snapshot occupied machines, or cross a billing boundary merely to stay warm                                                       |

## Milestone 7 — Codex execution

| Package                                                      | Relevant spec                | Dependencies          | Concrete deliverables                                                                                                                                                                  | Required tests                                                                                                                                       | Completion criteria                                                                                                                 | Security implications                                                                                                        |
| ------------------------------------------------------------ | ---------------------------- | --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| **M7.1 Immutable execution inputs and agent protocol**       | §§11.2, 12.3, 13.3           | M4.1, M5.3–M5.6, M6.6 | Attempt taxonomy; authoritative input snapshot builder; bounded structured result schema; instruction precedence; fresh-session protocol; source URL capture                           | Snapshot immutability/completeness; size/malformed output; precedence; unknown/additive fields                                                       | Every attempt can be reconstructed from durable inputs and records requested/resolved runtime values                                | Untrusted content is clearly delimited; hidden agent state and malformed claims have no authority                            |
| **M7.2 Read-only readiness pass**                            | §§2, 11.1, 12.1              | M7.1                  | Read-only checkout/temp layout; pre/post Git/index/worktree/untracked/submodule seals; structured plan/questions; ready/feedback transitions and Plane intent                          | Write attempts; untracked/submodule changes; ready vs clarification; cleanup and durable question numbering                                          | Every new task is assessed before implementation; no readiness write is carried forward                                             | Policy violations are recorded and checkout restored/recloned; readiness claims do not bypass deterministic state guards     |
| **M7.3 Script runner, deadlines, and cancellation**          | §§11.3, 12.2, 15.3           | M5.6, M6.5c, M7.1     | Strict noninteractive bootstrap/start/validation/stop runner; tagged output; platform/project bounds; descendant/container cleanup; timeout diagnostics                                | Exit/timeout matrix; foreground start kill; stop failure; cancellation at each stage; env-stage exposure                                             | Scripts run in specified order, cleanup always converges, and failure outcomes match retry policy                                   | Repository scripts are hostile; process trees/containers are bounded and receive only stage-authorized values                |
| **M7.4 Pinned Codex runtime and credential materialization** | §§12.3, 13                   | M5.3, M6.3, M7.1      | Exact CLI invocation; execution-only `CODEX_HOME`; just-in-time credential delivery/removal; model/effort discovery/fallback; process retry/rate reporting                             | Pinned-path integrity; agent-visible leak scan; fallback/unavailable model; auth/rate failure; post-exit removal                                     | Runtime choice and fallback are visible/audited; credentials are gone before reuse and no undocumented protocol drives domain logic | Credential is necessarily agent-readable during use; it must never enter prompt/repo/log/diagnostic/artifact paths           |
| **M7.5 Logs, attachments, evidence, and retention metadata** | §§6.4, 12.3, 16, 18          | M4.6, M6.4, M7.3      | Isolated attachment input; ordered compressed log chunks with caps/tails; evidence validation/thumbnails/metadata; scoped upload/download; retention deadlines                         | Traversal/symlink/archive/magic-byte/count/size; truncation diagnostics; unauthorized URL; attachment limits                                         | Artifacts are private, execution-owned, bounded, and still preserve final diagnostics after truncation                              | Opaque keys and short-lived audience-bound access; never archive repositories; untrusted files are never executed implicitly |
| **M7.6 Independent verification and execution outcomes**     | §§5.2, 10.2–10.3, 11.1, 12.4 | M7.2–M7.5             | Sealed result snapshot; deterministic validation records; Git tree/ancestry/path/authorship policy; credential-pattern scan; evidence/uncertainty decision; fenced outcome transitions | False agent claims; dirty/rewritten trees; workflow/submodule policy; secret matches without echo; late canceled success; required/optional evidence | No execution reaches publication handoff until every checkable claim is independently evaluated and recorded                        | Publication is blocked on credential/policy violations; useful failed work is preserved without being mislabeled ready       |

## Milestone 8 — GitHub collaboration

| Package                                                            | Relevant spec            | Dependencies           | Concrete deliverables                                                                                                                                                                 | Required tests                                                                                                                                   | Completion criteria                                                                                                     | Security implications                                                                                                                             |
| ------------------------------------------------------------------ | ------------------------ | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M8.1 GitHub webhooks, rate state, and routing**                  | §§10.1, 17–18, 32        | M3.3, M4.5             | Raw-body HMAC; delivery dedupe; App/install/repo validation; event normalization; persisted PR/branch/task routing; coordinated primary/secondary rate handling                       | Signature/content type; duplicate/out-of-order; wrong installation/repo; removal; Retry-After/reset; no route by repo alone                      | Authenticated events reach exactly the persisted task identity and rate limits pause only truth-dependent work          | Generic failures prevent tenant enumeration; provider sender/payload is untrusted until identity and current role resolution                      |
| **M8.2 Trusted clone/fetch and branch management**                 | §§10.1–10.2, 14.3        | M6.4–M6.5c, M7.6, M8.1 | Repo-scoped installation-token brokerage; full clone/LFS/public-submodule policy; normalized remote; collision-safe branches; target/base/ancestry records; narrow later fetch        | Token absence in args/files/logs; malicious Git URLs; private submodule rejection; branch collision; human-push ancestry                         | Supervisor prepares repositories and Codex never receives GitHub credentials; retries preserve authorized human commits | No force push, unexpected roots/targets, private submodules, or token-bearing Git configuration                                                   |
| **M8.3 Commit sealing, push, and pull-request publication**        | §§10.2–10.3, 12.4        | M7.6, M8.2             | Deterministic bot identity; one useful-work commit chance; trusted push; exact remote-SHA query; create/update/reopen/new-linked PR; safe PR body and evidence links                  | Clean/dirty work; missing ancestry; closed/missing branch; duplicate push/PR; exact SHA mismatch; workflow permission                            | Ready requires GitHub-confirmed SHA and PR; failed validation/uncertainty/evidence keeps draft with work preserved      | Rescan before push; installation token is least-scope and ephemeral; private evidence is never embedded publicly                                  |
| **M8.4 Commands, identity, review, and approval binding**          | §§9.4, 10.4, 18          | M2.4, M4.3, M8.1, M8.3 | Parser ignoring quotes/code/bots/edits; command version dedupe; GitHub numeric and Plane identity resolution; review eligibility; approval/head binding; UI-command equivalence       | Parser tables/fuzz; unknown/renamed users; multiple commands; stale head approval/merge; revoked role; reviewer repo eligibility                 | Only current authorized actors create commands, and a head change invalidates merge intent/approval                     | Never authorize by text, username, email alone, bot comment, or old authorization snapshot                                                        |
| **M8.5a Revision, retry, and restart flows**                       | §§9.3, 10.2–10.4, 11.3   | M7.1–M7.6, M8.3–M8.4   | Same-branch revision/retry; fresh-branch restart and superseded-PR linkage; closed-PR reopen/new-PR fallback; current eligibility/settings/grant resolution                           | Retry/revision/restart scenario matrix; missing branch/head/ancestry refusal; reopen fallback; pinned retry versus latest-settings restart       | Every continuation creates a new immutable execution and deterministically preserves or supersedes prior work           | Part one of parent M8.5; old workers/fences cannot overwrite newer heads and continuation revalidates current security gates                      |
| **M8.5b Human-push continuation and conflict repair**              | §§10.2–10.4, 11.3        | M8.5a                  | Fetch and preserve authorized human commits; full ancestry/root/authorship validation; detect incompatible rewrites; new conflict-repair execution using current authoritative inputs | Human push before/during/after feedback; valid divergent ancestry; rewrite/unrelated-root refusal; conflict success/failure; stale worker result | Linex incorporates safe human work without force push or history loss, and conflicts never mutate an earlier execution  | Part two of parent M8.5; untrusted branch history is verified before use and incompatible history requires restart rather than destructive repair |
| **M8.5c Check-failure episode and one-time repair**                | §10.4                    | M8.5a–M8.5b            | Durable check-failure episode identity; at most one automatic repair execution per unchanged episode/head; human-push reset; pending reconciliation; second failure feedback          | Duplicate/out-of-order check events; pending indefinitely; first/second failure; Manager restart; head change/human-push reset                   | Exactly one repair is scheduled for one failure episode and every further outcome is deterministic and visible          | Completes parent M8.5; provider event duplication cannot buy repeated paid work or bypass current-head verification                               |
| **M8.6 Merge and authoritative completion**                        | §§2, 5.2, 10.4, 11.1     | M8.1, M8.3–M8.5c       | Merge intent bound to head; immediate authority/approval/protection/check recheck; configured merge; direct human merge recognition; completion event/cleanup intents                 | Race: role/head/check changes; conflict; duplicate merge; direct merge; stale webhooks; merged retry rejection                                   | Only GitHub-confirmed merge permits completion; completed tasks never reopen                                            | Merge is a high-impact effect and fails closed on stale authority or uncertain GitHub truth                                                       |
| **M8.7 Plane status synchronization and lifecycle reconciliation** | §§9.3, 10.3–10.4, 17, 29 | M4.5, M7.2, M8.3–M8.6  | Origin-marked comments/labels/states; numbered questions mirrored across channels; GitHub-authoritative completion; five-minute Plane/GitHub reconciliation; `sync_failed` UI         | Full happy path; missed/delayed events; duplicate effects; Plane done/remove trigger/assignment; delayed completion sync                         | Plane and GitHub converge without altering authoritative merged state; drift remains visible/retryable                  | Linex effects cannot retrigger tasks; comments never leak membership, credentials, or private evidence                                            |

## Milestone 9 — Operational UI and administration

| Package                                                            | Relevant spec           | Dependencies                     | Concrete deliverables                                                                                                                                                                                                       | Required tests                                                                                                                                                                                                  | Completion criteria                                                                                                                    | Security implications                                                                                                                             |
| ------------------------------------------------------------------ | ----------------------- | -------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M9.1 UI shell, organization context, and dashboards**            | §§6.2, 19, 28           | M2R.3, M4.6, M6.2                | SvelteKit Node shell; responsive light/dark navigation; always-visible org switcher; admin banner; dashboard cards and bounded APIs                                                                                         | Multi-org cache/URL/stream isolation; responsive/keyboard/a11y; Viewer snapshots; 100-session smoke                                                                                                             | Organization switching clears private state and dashboards use bounded/cursor queries                                                  | UI has no DB access; tenant context in URL is reauthorized and cannot carry artifact URLs/private filters across tenants                          |
| **M9.2 Task operations, timeline, logs, and evidence UI**          | §§4.4, 16, 18–19        | M4.6, M7.5, M8.4–M8.7            | Search/filter/sort/shareable task list; detail/timeline; command controls; reconnecting live stream; terminal viewer; evidence gallery                                                                                      | Role E2E; cursor/search; live reconnect/resync; cancel/retry/restart/review/merge; log/evidence denial                                                                                                          | Users can observe and steer the full lifecycle while Viewers receive operational metadata only                                         | Never render raw HTML; download authorization and short-lived URLs are checked independently of UI state                                          |
| **M9.3 Setup, integrations, credentials, secrets, and members UI** | §§4, 8, 13, 15, 19      | M3.6, M5.2–M5.6                  | Complete setup wizard; settings/role/member editors; connection/credential health; secret/version/grant UI; one-time inputs and repeated warnings                                                                           | Role matrix E2E; no-readback; optimistic conflict; secret warning/a11y; suspended/revoked states                                                                                                                | Owner/Operator workflows expose only permitted metadata and every readiness blocker has an actionable safe explanation                 | Secret values are never re-rendered/cached; destructive/revocation actions are confirmed and reauthorized                                         |
| **M9.4 Notifications, audit, and organization export**             | §§19–20                 | M2R.3, M4.6, M7.5                | Complete audit query product over the M2.3 append-only foundation; 90-day in-app notifications; target reauthorization; audit browsing; async ZIP export with JSON/CSV and eligible artifacts; 24-hour links                | Notification expiry/reauthorize; audit completeness; export content exclusion; cross-tenant/expired link; large bounded export                                                                                  | Owners/Admins can trace actions and obtain a compliant export without repositories, secrets, ciphertext, or platform data              | Export generation/download are audited; blobs remain private and audience-bound                                                                   |
| **M9.5 Admin operations and platform settings**                    | §§4.5, 14, 19, 21.3, 22 | M2R.3, M4.4–M4.5, M6.6           | Admin replicas/queues/workers/provider/outbox views; revisioned concurrency/allowlists/CLI/timeouts/retention/maintenance; predefined worker actions; safe errors                                                           | Non-admin denial; cross-tenant audit; revision conflicts; maintenance; reason-required outbox/worker actions; no remote shell                                                                                   | Admins can diagnose and recover predefined failure modes with full attribution                                                         | No impersonation, plaintext secrets, arbitrary shell, or nullable-tenant admin path; platform changes are revisioned/audited                      |
| **M9.6a Retention and destructive purge operations**               | §§4.5, 8.5, 16–17       | M2R.3, M3.4, M6.6, M9.4–M9.5     | Organization/user destructive lifecycle and self-delete rules; retention deadlines; immediate logical denial; idempotent scoped mark/sweep jobs; object/provider cleanup; recovery windows; tombstones and admin visibility | Clock-boundary/manual purge; organization/user/project delete and restore; multi-org session preservation; unauthorized logically deleted access; retry/crash; shared-resource and cross-tenant deletion safety | Project/org/user/artifact purges converge visibly without deleting shared or other-tenant resources or another tenant's global session | Part one of parent M9.6; destructive scopes are resolved in Rust before deletion, fenced, audited, and retryable                                  |
| **M9.6b Production deployment, migration, and graceful operation** | §§21–22                 | M1.4–M1.5, M4.4–M4.6, M6.6, M9.5 | Production Compose/Traefik and multi-VM topology docs; explicit migrate-once procedure; schema compatibility/readiness; rolling deployment and graceful shutdown/recovery runbooks                                          | Production routing/port exposure; concurrent startup without migration race; clean/upgrade/failed migration; shutdown during jobs/SSE/worker connection                                                         | Deployments preserve durable work across replica replacement and expose only intended TLS routes                                       | Part two of parent M9.6; no internal service/credential is exposed and destructive migration requires its own ADR/restore gate                    |
| **M9.6c Backup, restore, and disaster-recovery operations**        | §§21–23                 | M5.1, M9.6a–M9.6b                | Encrypted PostgreSQL/S3 backup hooks; separate key-recovery procedure; retention verification; isolated restore runbook; quarterly rehearsal checklist and evidence format                                                  | Scheduled backup/config review; corrupted/missing key failure; isolated restore; tenant/RLS/ciphertext/artifact integrity; RPO/RTO measurement                                                                  | A documented owner can restore an isolated environment within stated targets and prove tenant separation before service                | Completes parent M9.6; keys and backup data use separate control, purged data ages out within 30 days, and a backup is not trusted until restored |

## Milestone 10 — Hardening and release

| Package                                                      | Relevant spec                               | Dependencies                        | Concrete deliverables                                                                                                                                    | Required tests                                                                                                         | Completion criteria                                                                                                        | Security implications                                                                                           |
| ------------------------------------------------------------ | ------------------------------------------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| **M10.1 Deterministic integration scenario matrix**          | §§25.3–25.5, 29                             | M4.7, M8.7, M9.2–M9.6c              | Expand the M4.7 production-path harness into automated fake-provider implementations of all 17 specified scenarios; failure artifacts and stable seeds   | All scenarios in §25.5, provider denial/rate/duplicate/out-of-order variants                                           | Matrix passes repeatedly from clean state and after injected Manager restarts                                              | Validates preservation, idempotency, fencing, revocation, and unauthorized object denial end to end             |
| **M10.2 Security verification and threat-model closure**     | §§5, 15–16, 24–25.4; `docs/threat-model.md` | All security-boundary packages      | Adversarial suite; dependency/license/secret scans; penetration-review checklist; mitigations and residual-risk updates                                  | OAuth/webhook/token timing; RLS; SSRF/rebinding; traversal/archive/symlink; sandbox/egress; secret/log/browser headers | No open critical/high risk without explicit owner disposition; every threat has tested mitigation or documented acceptance | Release evidence must demonstrate tenant/control-plane credential isolation, not merely assert it               |
| **M10.3 Multi-replica, recovery, and scale qualification**   | §§5.3, 17, 21.2–21.3, 28–29                 | M10.1                               | Multi-process lease/outbox/SSE tests; crash/failover campaigns; seeded scale dataset/query-plan report; bounded load guidance                            | 100 org/1k project/10k task/10 worker/100 session targets; stale fences; queue fairness; graceful shutdown             | Correctness is unchanged with interchangeable Manager/UI replicas and target data volumes avoid tenant-wide scans          | Load/failure must not cause authorization-cache, lease, or tenant-context bleed                                 |
| **M10.4 Accessibility and browser hardening**                | §§19, 24, 25.6                              | M9.1–M9.3, M10.1                    | Full Playwright critical-path suite; automated WCAG 2.2 AA; keyboard/reduced-motion/live announcements; CSP/frame/referrer policy verification           | Role/setup/task/secret/admin flows in both themes and key viewports; a11y/keyboard; XSS/HTML fixtures                  | WCAG 2.2 AA has no release-blocking failures; practical AAA gaps are tracked separately                                    | Safe Markdown and strict browser headers contain malicious provider/agent content                               |
| **M10.5 Release, upgrade, restore, and compliance gate**     | §§21–23, 26, 31–32                          | M9.6c, M10.2–M10.4                  | CI release pipeline; image/version pinning; upgrade/rollback/restore runbooks; notices/SBOM; provider-version ADR/changelog procedure; release checklist | Fresh install/upgrade/restore; reproducible image/client; Compose smoke; vulnerability/license/secret scans            | Artifacts and docs are reproducible, schema-compatible, restorable, and legally reviewed before public launch              | Qualified counsel review is external; releases fail on missing encryption keys, insecure config, or scan policy |
| **M10.6 Real-provider acceptance and v1 definition of done** | §§2, 29, 32                                 | M10.1–M10.5; external test accounts | Controlled Plane → Hetzner/Codex → GitHub → Plane runbook/results; provider permission verification; final requirements sign-off and non-goal audit      | Primary real-account lifecycle; direct/command merge; cleanup; optional live contract suites                           | Every §29 criterion has evidence, all CI/a11y gates pass, and future features remain disabled                              | Use dedicated least-privilege test tenants/repos and scrub credentials/artifacts after acceptance               |

## Planned ADR gates

Create ADRs before, not after, these choices are implemented:

1. Rust-owned business logic, the RLS-helper exception, and the pre-deployment rewrite are fixed by [ADR-0016](adr/0016-rust-owned-business-logic-and-predeployment-migration-rewrite.md); M2R MUST complete before M3 begins.
2. AEAD and key lifecycle follow [ADR-0036](adr/0036-credential-key-lifecycle.md) (M5.1).
3. Public GitHub App manifest, operation-specific token permissions, and pinned REST version (M3.3/M8.1).
4. Execution persistence semantics are fixed by [ADR-0001](adr/0001-execution-persistence.md); M4.1 MUST implement its immutable definition, append-only facts/results, and fenced mutable projection through Rust-owned transitions.
5. Worker enrollment/assignment identity scoping is fixed by [ADR-0002](adr/0002-worker-identity-and-execution-capabilities.md); M6.4 MUST keep generation authentication separate from execution authorization.
6. Worker image provenance, IPv6 strategy, rootless runtime, and isolation enforcement (M6.3/M6.5a–M6.5c).
7. Public API compatibility/versioning and signed cursor scheme (M1.3/M4.6).
8. Any destructive production migration or replacement of a prescribed technology.

## Planning risks and package-size guardrails

- M2R is a blocking bridge, not an invitation to combine feature work with the migration. Preserve public behavior, characterize concurrency first, keep Rust operations beside their SQL/tests, and do not merge M3+ until the final clean-database gate passes.
- M6.5 is the parent of M6.5a–M6.5c. No child or isolated test result represents a complete containment boundary; the combined hostile-workload suite is mandatory.
- M8.5 is the parent of M8.5a–M8.5c. Preserve these divisions even if their implementations share migrations or provider fixtures.
- M9.6 is the parent of M9.6a–M9.6c. Keep destructive purge code, deployment/migration behavior, and backup/restore operations independently reviewable.
- M10.2 is a release gate, not a single late testing sprint: its suite and threat-model evidence must accumulate with each earlier package.

## Prerequisites and specification observations

No product-policy question blocks fake-backed implementation. Before the named later gates, the project will need:

- Explicit pinned Rust, Node, pnpm, Codex CLI, GitHub REST API, image, and dependency versions (M1.1, M3.3, M6.3). These are technical choices; record material ones in ADRs.
- Dedicated GitHub OAuth/App, Plane Cloud, Hetzner, OpenAI/ChatGPT, PostgreSQL, and S3 test resources for M10.6; fake-backed work does not depend on them.
- Hetzner network/firewall IDs and an immutable worker image ID before live worker qualification.
- An operations owner and storage destinations for backup/restore rehearsal, plus qualified legal counsel for the pre-launch license review.

Track these without secrets in [`docs/operations/external-prerequisites.md`](operations/external-prerequisites.md). Real identifiers and credentials belong only in the approved deployment secret/configuration system.

Two formerly ambiguous implementation semantics are now explicit in the authoritative specification and their accepted ADRs:

- Section 14.4 plus [ADR-0002](adr/0002-worker-identity-and-execution-capabilities.md) define a generation-scoped transport identity that has no tenant/task data capability while unassigned and a separate short-lived execution capability issued atomically with assignment.
- Section 11.2 plus [ADR-0001](adr/0001-execution-persistence.md) keep the attempt definition and input references immutable, record lifecycle facts/results append-only, and permit only a guarded/fenced mutable projection that is never the sole historical authority.

No direct contradiction among externally observable v1 requirements was found during planning.
