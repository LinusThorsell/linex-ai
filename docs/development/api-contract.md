# Manager API contract shell

ADR-0004 defines the public compatibility and generation policy. M1.3 established `/api/v1` and the operational health endpoints. M2.1 adds GitHub OAuth initiation/completion and a read-only authenticated identity projection. M2.2 adds CSRF-token acquisition and committed current-session logout under ADR-0010.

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
`verified_email_status`, `invitation_eligible`, `organization_access:"none"`,
and `platform_administrator`. The final field is derived only from the
configured numeric GitHub-ID allowlist. It is informational in M2.1 and grants
no platform-admin API path.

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

Compatible v1 changes may add operations, error codes, or optional response fields. Renames, removals, semantic/type changes, newly required response fields, and repurposed error codes require a new API version and a superseding ADR. M4.6 owns opaque signed/server-validated cursor encoding under ADR-0004; M1.3 implements no cursors, SSE, idempotency keys, or revision APIs.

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
