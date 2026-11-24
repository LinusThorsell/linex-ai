# Manager API contract shell

ADR-0004 defines the public compatibility and generation policy. M1.3 established `/api/v1` and the operational health endpoints. M2.1 adds GitHub OAuth initiation/completion and a read-only authenticated identity projection. M2.2 adds CSRF-token acquisition and committed current-session logout under ADR-0010. M2.3 adds organization, membership, suspension, and audited platform-administration contracts under ADR-0012. M2.4 adds project-role administration and capability-specific current-authority checks under ADR-0014. M2.5 adds the structurally Viewer-safe project projection under ADR-0015.

ADR-0016/M2R changes the internal persistence implementation only. Existing
HTTP operations, error codes, cookie/session behavior, authorization outcomes,
DTOs, and audit meaning are parity constraints, not migration opportunities.
Any intentional public change still follows ADR-0004 independently.

## Health endpoints

| Endpoint            | Status | Exact body               | Semantics                                                                                    |
| ------------------- | -----: | ------------------------ | -------------------------------------------------------------------------------------------- |
| `GET /health/live`  |    200 | `{"status":"alive"}`     | The Manager process and event loop can serve a request; no external dependency is consulted. |
| `GET /health/ready` |    200 | `{"status":"ready"}`     | Configuration is valid and the database probe reports healthy.                               |
| `GET /health/ready` |    503 | `{"status":"not_ready"}` | The database probe is absent or unhealthy; no private reason is exposed.                     |

M1.4 uses the real PostgreSQL probe whenever a runtime URL is configured. It performs a fresh bounded connection, role, session, schema, RLS, privilege, and migration-history check. An absent local-development URL, unavailable database, pending/failed/drifted/newer schema, or unsafe installation returns the same public 503 without private detail. There is no production override that fakes readiness. Liveness remains 200 when readiness is 503.

Unsupported health methods return 405 through the safe error envelope. Unknown `/api/v1` paths return 404. Every response has `Cache-Control: no-store` and a Manager-generated UUIDv7 `X-Request-ID`.

## GitHub OAuth and current identity

| Endpoint                                  | Status | Response / behavior                                                                                                                                            |
| ----------------------------------------- | -----: | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /api/v1/auth/github/authorizations` |    201 | `{authorization_url, expires_at}`; sets a ten-minute HttpOnly, host-only, SameSite=Lax browser-binding cookie                                                  |
| `GET /api/v1/auth/github/callback`        |    303 | Consumes the state/binding attempt exactly once and redirects only to the configured UI `/auth/complete` path                                                  |
| `POST /api/v1/auth/github/completion`     |    200 | Consumes the five-minute result cookie exactly once; returns `{status:"authenticated", next_path:"/no-access"}` only when the final session also authenticates |
| `GET /api/v1/me`                          |    200 | Returns the bounded identity/no-organization projection for a valid server-side session                                                                        |
| `GET /api/v1/auth/csrf-token`             |    200 | Returns `{csrf_token}` for the authenticated session; always `no-store`; UI retains it only in memory                                                          |
| `POST /api/v1/auth/logout`                |    204 | Invalidates the authenticated current session in PostgreSQL, then clears the exact session cookie                                                              |

The two browser-initiated POSTs require the exact configured UI `Origin`.
Completion additionally requires `X-Linex-Auth-Completion: 1`. Credentialed
CORS allows only that exact origin and the named methods/headers; there is no
wildcard or reflected-origin fallback.

The generated logout operation also declares its mandatory, bounded
`X-CSRF-Token` header, so a contract-only client cannot construct the request
without the synchronizer proof. Authorization-start persistence failures from
either the rate limiter or attempt store are declared and returned as 503
`service_unavailable` without setting a browser-binding cookie.

`/me`, `/auth/csrf-token`, and `/auth/logout` are composed under the reusable
authenticated-browser boundary. It accepts exactly one bounded canonical
session cookie, performs one hash-based PostgreSQL authentication/conditional
renewal operation, and injects typed identity/session context. Every method
except GET, HEAD, and OPTIONS under that boundary automatically requires exact
Origin, JSON content type, a canonical session-bound `X-CSRF-Token`,
constant-time comparison, and valid Fetch Metadata when present. Handler code
cannot opt out by forgetting a helper. The OAuth callback and non-authorizing
completion shuttle are intentionally outside this middleware.

The callback query is closed to `code`, `state`, and GitHub's three error
fields, rejects duplicates/unknowns/oversized values, and never reflects an
input. All terminal callback outcomes clear the browser-binding cookie and use
a fixed clean UI redirect, including failures to persist a completion result.
Successful callback attempt/session/completion state commits atomically before
the final session and completion cookies are emitted. The authorization URL necessarily carries the
short-lived OAuth state and PKCE challenge; no code, state, token, provider
error, email, or other PII enters a Linex redirect or completion DTO.

The self projection contains `id`, mutable `github_login`/`display_name`,
`verified_email_status`, `invitation_eligible`, `organization_access`,
and `platform_administrator`. The final field is derived only from the
configured numeric GitHub-ID allowlist. It is informational in M2.1 and grants
no authority by itself; M2.3 admin handlers independently re-establish numeric
allowlist authority. `organization_access` is `available` when at least one
membership exists, including a suspended organization, and otherwise `none`.

OAuth failures use only the stable codes `oauth_flow_invalid` (400),
`oauth_provider_denied` (401), `oauth_email_verification_required` (403), `oauth_scope_invalid` (403),
`oauth_provider_unavailable` (502), and `rate_limited` (429). An invalid session
uses `authentication_required` (401), and any CSRF failure uses the
non-oracular `csrf_validation_failed` (403). PostgreSQL/session-store outage is
`service_unavailable` (503), not a false 401, and does not clear the session
cookie; control-plane invariant failures use `internal_error` (500). Every response carries the authoritative
`X-Request-ID`, and error bodies use the same value. Local 429 responses also
carry a bounded numeric `Retry-After` seconds value.

Logout is intentionally not a blanket idempotent 204. A valid current session
returns 204 only after revocation commits and then clears the cookie. A missing,
malformed, unknown, expired, revoked, or concurrently invalidated session is
401; confirmed malformed/invalid credentials clear the stale cookie. Invalid
Origin/CSRF is 403. Persistence failure before commit is 503 and leaves the
cookie untouched. See [browser sessions and request security](browser-security.md)
for the full route, cookie, and header matrices.

## Organizations, memberships, and platform administration

All routes below are under the M2.2 authenticated-browser boundary. Unsafe
methods therefore require exact UI `Origin`, JSON content type, the current
session's `X-CSRF-Token`, and valid Fetch Metadata when supplied. A client
cannot opt out per route.

| Route                                                                                                    | Authorization                                             | Success                                            |
| -------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- | -------------------------------------------------- |
| `GET /api/v1/me/organizations`                                                                           | current active user                                       | 200 current-user page                              |
| `GET /api/v1/organizations/{organization_id}`                                                            | active organization member                                | 200 organization + `ETag`                          |
| `PATCH /api/v1/organizations/{organization_id}`                                                          | Owner                                                     | 200 organization + `ETag`                          |
| `GET /api/v1/organizations/{organization_id}/members`                                                    | active organization member                                | 200 member page                                    |
| `POST /api/v1/organizations/{organization_id}/members`                                                   | Owner                                                     | 201 member + `Location` + `ETag`                   |
| `PATCH /api/v1/organizations/{organization_id}/members/{membership_id}`                                  | Owner                                                     | 200 member + `ETag`                                |
| `DELETE /api/v1/organizations/{organization_id}/members/{membership_id}`                                 | Owner                                                     | 204                                                |
| `GET /api/v1/admin/configuration`                                                                        | configured platform administrator                         | 200 fingerprint and count                          |
| `GET /api/v1/admin/organizations`                                                                        | configured platform administrator                         | 200 organization page                              |
| `POST /api/v1/admin/organizations`                                                                       | configured platform administrator                         | 201 organization/first Owner + `Location` + `ETag` |
| `GET/PATCH /api/v1/admin/organizations/{organization_id}`                                                | reason-bearing organization-scoped platform administrator | 200 organization + `ETag`                          |
| `POST /api/v1/admin/organizations/{organization_id}/suspend`                                             | reason-bearing organization-scoped platform administrator | 200 organization + `ETag`                          |
| `POST /api/v1/admin/organizations/{organization_id}/reactivate`                                          | reason-bearing organization-scoped platform administrator | 200 organization + `ETag`                          |
| `GET/POST /api/v1/admin/organizations/{organization_id}/members`                                         | reason-bearing organization-scoped platform administrator | 200 page / 201 member                              |
| `PATCH/DELETE /api/v1/admin/organizations/{organization_id}/members/{membership_id}`                     | reason-bearing organization-scoped platform administrator | 200 member / 204                                   |
| `GET /api/v1/admin/users/{user_id}`                                                                      | reason-bearing global platform administrator              | 200 user + `ETag`                                  |
| `POST /api/v1/admin/users/{user_id}/suspend`                                                             | reason-bearing global platform administrator              | 200 user + `ETag`                                  |
| `POST /api/v1/admin/users/{user_id}/reactivate`                                                          | reason-bearing global platform administrator              | 200 user + `ETag`                                  |
| `GET/POST /api/v1/projects/{project_id}/roles`                                                           | current Organization Owner                                | 200 assignment page / 201 assignment               |
| `PATCH/DELETE /api/v1/projects/{project_id}/roles/{assignment_id}`                                       | current Organization Owner                                | 200 assignment + `ETag` / 204                      |
| `GET /api/v1/projects/{project_id}`                                                                      | current Owner or assigned Viewer+                         | 200 Viewer-safe project projection                 |
| `GET/POST /api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles`                     | reason-bearing organization-scoped platform administrator | 200 assignment page / 201 assignment               |
| `PATCH/DELETE /api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}` | reason-bearing organization-scoped platform administrator | 200 assignment + `ETag` / 204                      |

Organization responses expose UUIDv7 ID, display name, `active`/`suspended`
state, numeric revision, and UTC lifecycle timestamps. Current-user rows add
the caller's membership ID, `owner`/`member` role, membership revision, and
membership creation time. Ordinary member rows expose membership ID, GitHub
login, optional display name, role, revision, creation time, and an authorized
suspended-user indicator; only admin rows additionally expose internal user
ID. Neither projection contains a verified email. User admin detail exposes
only ID, GitHub metadata, lifecycle, revision, and lifecycle timestamps.

Project-role responses expose assignment and project UUIDv7 IDs, the stable
organization-membership discriminator, current GitHub login/display name,
`operator`/`developer`/`viewer` role, positive revision, and UTC timestamps.
They never expose email or infer authority from the response. Owners have
implicit project authority and therefore never appear as explicit assignment
rows. A Member without an assignment has no project access. Operator includes
Developer and Viewer; Developer includes Viewer. Role administration itself is
Owner/platform-administrator-only, so an Operator cannot list or mutate it.

The M2.5 project read returns exactly `{id, created_at}`. Its application,
transport, and repository projection types physically omit source,
repository/provider configuration, credentials, prompts, logs, attachments,
artifacts, and presigned URLs. The PostgreSQL query selects only the two
allowed columns. Current Owners and assigned Viewer/Developer/Operator members
may read it; unassigned members, outsiders, wrong-tenant project IDs, and
guessed or malformed UUIDs receive the same non-enumerating 404. This endpoint
does not imply a project list, source projection, task stream, object download,
or SSE contract.

Organization creation accepts `{display_name, first_owner_email}` and creates
the organization and first Owner atomically. Membership creation accepts one
complete `{email, role}`. Names are trimmed, NFC normalized, free of controls,
and 1–120 UTF-8 bytes. Email is at most 320 bytes and is normalized with the
same Unicode case-fold, NFC, and strict IDNA rules as the current GitHub
snapshot. No partial lookup, candidate response, suggestion, directory,
invitation, authentication, merge, or relink exists. Zero, multiple,
unverified, and suspended matches all return 404
`eligible_account_not_found`; an existing visible membership returns 409
`membership_exists`.

Organization and membership creation require exactly one `Idempotency-Key` of
16–128 ASCII alphanumeric/`.`/`_`/`~`/`-` characters. Scope is authenticated
actor + operation, plus organization for membership operations. The stored key
is a SHA-256 digest and the privacy-preserving request fingerprint is HMAC-SHA-256;
the exact email and key are not persisted. An identical replay within 24 hours
returns the original status/body/ETag/Location. Changed input with the same key
returns 409 `idempotency_key_reused`; a missing key is 400
`idempotency_key_required`.

Project-role creation uses the same bounded header and 24-hour durable replay
rules. Its fingerprint includes the exact project, target membership, role,
route audience, and—on a platform route—the normalized administrative reason.
The server-generated assignment ID is not caller input. The same key with any
different effect or audit meaning returns `idempotency_key_reused`.

Every returned mutable resource has a strong `ETag: "rev-N"`. PATCH, DELETE,
suspend, and reactivate require exactly one matching `If-Match: "rev-N"`.
Missing is 428 `precondition_required`; malformed input is 400
`invalid_request`; stale input is 412 `revision_conflict`. Explicit transition
endpoints use an empty JSON object and return 409 `invalid_transition` for a
no-op/wrong transition. Final-Owner and administrator lockout protection return
409 `final_owner_required` and `administrator_lockout_prevented`.

Admin detail, member, organization transition, and user routes require exactly
one trimmed, control-free `X-Linex-Admin-Reason` of 1–500 UTF-8 bytes. Global
organization/configuration list and creation calls are inherently global and
do not accept arbitrary reason text. Every cross-tenant admin read commits its
required append-only audit event before returning protected data. Membership
and admin mutations commit their audit event with the state change; audit
failure fails the operation closed. Audit metadata never contains email,
browser/OAuth/session/CSRF/idempotency credentials, source, or request bodies.

Lists accept `limit` 1–100 (default 25) and an opaque canonical base64url v1
cursor bound to route scope or organization. Ordering is ascending
`(created_at, UUID)`. Invalid, oversized (>512 characters), noncanonical,
wrong-version, or cross-scope cursors return 400 `invalid_request`, and every
page independently repeats authorization/audit where applicable.

Role cursors additionally bind the effective organization, project, and
ordinary-Owner versus platform-administrator audience. A cursor copied to a
different project, tenant, or admin route is invalid. Ordinary role requests
reload current PostgreSQL-backed user, organization, membership, project, and
assignment authority. Admin role lists first re-establish current numeric
administrator authority, then validate the path/audience-bound cursor, and only
then load project authority; a malformed cursor cannot cause an unaudited
project lookup or existence-dependent response. Role responses or UI visibility
are never authorization.

Malformed/guessed organization, project, assignment, membership, and user IDs
return the same 404 `not_found` as an inaccessible target. Insufficient
authority for a project the actor can otherwise access is 403. A known suspended organization returns
403 `organization_suspended` only to its own member; guesses remain
non-enumerating. Missing/invalid session is 401; non-Owner/non-admin authority
is 403; CSRF is 403; bounded validation is 422; persistence failure is 503.
Every response retains the same safe request-ID contract.

## Immutable project settings

M3.5 adds current settings GET, complete-document PATCH, and immutable history
GET at `/api/v1/organizations/{organization_id}/projects/{project_id}/settings`
and `/settings/history`. The corresponding `/api/v1/admin/organizations/...`
routes use the separate reasoned, organization-scoped administrator authority.
Ordinary configuration access requires Owner or assigned Operator authority.

Current reads return the numeric project aggregate revision and strong ETag.
PATCH requires `If-Match` plus `expected_settings_number` (explicit null for an
unsaved head); missing conditions return 428 and stale conditions return 412.
Every requested field must be present. Omitted or unknown fields return the
stable 400 envelope. History is cursor-paginated at 10 records by default, up to
25; cursors bind organization, project and access plane. Mutation uses the
existing session/CSRF boundary. A 422 may expose the static
`X-Linex-Validation-Field` header without submitted content or Bash diagnostics.
See [project settings](project-settings.md) and [ADR-0020](../adr/0020-immutable-project-settings.md)
for exact normalization, default snapshots, timeout bounds and task-pin contracts.

## Public errors and request correlation

Public HTTP errors contain exactly one nested object:

```json
{
  "error": {
    "code": "not_found",
    "message": "The requested resource was not found.",
    "request_id": "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9"
  }
}
```

The request ID in the body matches `X-Request-ID`. Caller-supplied request IDs are removed and never become authoritative. Internal diagnostic sources, stack traces, secret values, raw input, and provider payloads cannot be mapped into this DTO.

Compatible v1 changes may add operations, error codes, or optional response fields. Renames, removals, semantic/type changes, newly required response fields, and repurposed error codes require a new API version and a superseding ADR. M2.3 cursors are opaque, versioned, canonical, and scope-bound; M4.6 owns the stronger signed/server-validated cursor design for broader business collections and SSE. M2.5 introduces authorization seams but no SSE endpoint.

## Structured request tracing

The JSON request completion event allowlists `request_id`, HTTP method, matched route template, status code, elapsed milliseconds, trusted-immediate-proxy flag, and success/failure. It does not record the raw URI/query, request or response bodies, headers, cookies, authorization values, arbitrary error sources, or peer-supplied request IDs. Readiness warnings use a bounded internal reason enum.

## Contract generation

Rust DTOs and handler annotations are the only editable contract source. The flow is:

```text
crates/manager HTTP DTOs/annotations
  -> linex-manager openapi
  -> openapi/manager-v1.json
  -> @hey-api/openapi-ts 0.99.0
  -> manager-ui/src/lib/api/generated/
```

Run `make generate` after an intentional Rust contract change. It generates two independent temporary trees, requires byte-identical OpenAPI and TypeScript outputs, then replaces the checked-in artifacts. The generated client bundles a typed Fetch transport plus SDK functions and interfaces; generated files are not hand-edited.

Run `make generate-check` for read-only verification. It independently generates twice and compares the complete file lists and bytes with the checkout. Drift fails without first rewriting the checkout. `make test` includes this check.

The OpenAPI artifact is not served at runtime. `cargo run --locked -p linex-manager -- openapi` emits its canonical JSON form directly and does not load deployment configuration or initialize tracing.

## Tasks and live updates

The [task API contract](task-api.md) records the M4.6 task list, detail,
timeline, operation and SSE surfaces, including scope, replay and
projection rules.
