# Browser sessions and request security

ADR-0010 defines M2.2's binding session, CSRF, cookie, and browser-header
decisions. This guide describes the implemented developer and operator
contract. PostgreSQL is authoritative; restarting or switching Manager replicas
does not alter session behavior.

## Session lifecycle

The browser receives one opaque 256-bit session value. It contains no claims
and is accepted only in the configured host-only HttpOnly cookie. PostgreSQL
stores a domain-separated verifier hash, not the raw value. The session row is
global identity state and deliberately contains no organization membership,
role, suspension cache, or platform-admin authority.

Each issued session pins its configured inactivity timeout. The default and
maximum are seven days. Its absolute deadline is set once, defaults to thirty
days, and never moves. Authentication uses database time and renews only when:

```text
database time >= last_seen_at + min(24 hours, pinned inactivity / 4)
```

Eligible renewal atomically moves `last_seen_at` to database transaction time
and inactivity expiry to `min(database time + pinned inactivity,
absolute_expires_at)`. Earlier requests are read-only apart from the row lock.
At either exact expiry boundary the session is invalid. Renewal never emits a
new cookie because the cookie is already capped by absolute lifetime.

`POST /api/v1/auth/logout` invalidates only the authenticated current session.
Multiple sessions per user remain supported. The internal user-wide primitive
is used by M2.3 in the same transaction as user suspension and required audit;
there remains no public log-out-all route or active-session screen.
Reactivation never revives a credential. Rotation
atomically installs a new credential/CSRF value, preserves the original absolute
deadline, and invalidates the old session before its cookie can be emitted.
Revocation samples one PostgreSQL clock value only after acquiring the user or
terminal session-row serialization lock. Rotation ancestors are retained until
their shared absolute deadline, so cleanup between authentication and delayed
logout body handling cannot orphan an active replacement.

## Authenticated route composition

Cookie-authenticated API routes belong under the authenticated-browser router
in `crates/manager/src/http/mod.rs`. Do not call a session helper from an
individual handler and do not place an authenticated route on the public OAuth
router. The shared boundary:

1. bounds and parses exactly one configured session cookie;
2. requires canonical 43-character unpadded base64url representing 32 bytes;
3. hashes it and performs one PostgreSQL authenticate/conditional-renew
   operation;
4. injects typed authenticated session/user context;
5. automatically runs CSRF validation for every method except GET, HEAD, and
   OPTIONS.

OAuth callback and completion operations remain outside this boundary because
the callback is not an authenticated browser mutation and completion is a
non-authorizing one-time result shuttle. Browser-initiated OAuth POSTs retain
their own exact-Origin protocol.

Future non-browser authentication schemes must have a distinct router and
credential type. They must not become an exemption inside cookie middleware.

## CSRF protocol

`GET /api/v1/auth/csrf-token` requires the session cookie and returns:

```json
{ "csrf_token": "<canonical base64url value>" }
```

The response is `Cache-Control: no-store`. The value is 32 random bytes bound to
that session. The generated UI client holds it only in module memory and sends
it as `X-CSRF-Token`. It is cleared after committed/confirmed sign-out and
refetched once after a stale-token 403, covering a concurrent session rotation.
It is never placed in localStorage, sessionStorage, a URL, a log, a trace,
analytics, an error, or a cross-tab message.

An unsafe cookie-authenticated request must provide exactly one of each:

| Input            | Accepted value                                                                      |
| ---------------- | ----------------------------------------------------------------------------------- |
| `Origin`         | Exact configured UI origin; missing and `null` are rejected                         |
| `Content-Type`   | `application/json`, optionally one `charset=utf-8` parameter                        |
| `X-CSRF-Token`   | Canonical unpadded base64url for exactly 32 bytes; constant-time session comparison |
| `Sec-Fetch-Site` | Optional defense in depth; if present, `same-origin` or `same-site` only            |

Duplicates, malformed values, form content types, foreign-session tokens, and
oversized/noncanonical tokens all return the same 403
`csrf_validation_failed`. Credentialed CORS accepts only the exact UI origin
and explicitly named methods/headers. SameSite=Lax remains defense in depth.

## Routes and failures

| Route                                        | Session boundary                 | CSRF                         | Result                                                                             |
| -------------------------------------------- | -------------------------------- | ---------------------------- | ---------------------------------------------------------------------------------- |
| `POST /api/v1/auth/github/authorizations`    | no                               | separate exact Origin        | creates OAuth attempt                                                              |
| `GET /api/v1/auth/github/callback`           | no                               | exempt; provider redirect    | fixed clean UI redirect                                                            |
| `POST /api/v1/auth/github/completion`        | no authorization from completion | separate exact Origin/header | consumes non-authorizing result; validates final session for authenticated outcome |
| `GET /api/v1/me`                             | yes                              | safe method                  | current identity projection                                                        |
| `GET /api/v1/auth/csrf-token`                | yes                              | safe method                  | session-bound token                                                                |
| `POST /api/v1/auth/logout`                   | yes                              | automatic                    | 204 only after committed invalidation                                              |
| `GET /api/v1/me/organizations`               | yes                              | safe method                  | current user's memberships                                                         |
| `GET /api/v1/organizations/*`                | yes                              | safe method                  | member/Owner tenant reads                                                          |
| `PATCH/POST/DELETE /api/v1/organizations/*`  | yes                              | automatic                    | Owner mutations after authoritative recheck                                        |
| `GET /api/v1/projects/*/roles`               | yes                              | safe method                  | current Owner role read after PostgreSQL-backed capability check                   |
| `PATCH/POST/DELETE /api/v1/projects/*/roles` | yes                              | automatic                    | current Owner role mutation with conditional/idempotent contract                   |
| `GET /api/v1/admin/*`                        | yes                              | safe method                  | numeric-allowlist authorization and required durable audit                         |
| `PATCH/POST/DELETE /api/v1/admin/*`          | yes                              | automatic                    | reasoned audited platform mutation                                                 |

Missing, malformed, unknown, expired, and revoked credentials are publicly
indistinguishable 401 responses. A confirmed malformed/invalid credential
clears the cookie; a missing credential does not. PostgreSQL acquisition/query/
commit failure returns safe 503 and never clears the cookie. Internal invariant
failure is 500. This lets the UI remain on its current screen with a request ID
during an outage rather than redirecting in a loop or discarding a potentially
valid session.

Every M2.3–M2.5 protected transaction also locks and rechecks the authenticated user's active
state after installing its transaction-local context. User suspension takes
the corresponding exclusive user serialization lock. A request therefore
either commits before suspension and is followed by all-session revocation, or
runs after suspension and fails closed; stale tenant/admin work cannot commit
after the suspension transaction.

The logout UI announces pending/success/failure state, exposes only the stable
message and request ID, supports keyboard operation, and redirects only after a
204 committed logout or a token-free `BroadcastChannel` notification emitted by
another tab after such a commit. A 401 logout race is displayed as already
inactive with an explicit sign-in link.

## Cookie matrix

| Environment      | Name                                 | Attributes                                                         | Domain setting |
| ---------------- | ------------------------------------ | ------------------------------------------------------------------ | -------------- |
| Development/test | default `linex_session`              | `Path=/; HttpOnly; SameSite=Lax`; Secure may be enabled explicitly | must be empty  |
| Production       | configured name must begin `__Host-` | `Path=/; HttpOnly; SameSite=Lax; Secure`                           | must be empty  |

Clearing repeats the exact name, path, host-only scope, HttpOnly, SameSite, and
Secure settings and adds `Max-Age=0` plus the epoch `Expires`. Any nonempty
`LINEX_SESSION_COOKIE_DOMAIN` fails configuration in every environment. Neither
IP address nor User-Agent is an authorization condition.

## Header ownership

Manager applies a non-rendering `default-src 'none'` CSP and the complete
ADR-0010 baseline to every API success, error, redirect, and not-found response.
SvelteKit owns its rendering CSP and remaining UI headers. Production uses
SvelteKit `mode: auto`, self-only sources, frame denial, and
`upgrade-insecure-requests`, with no `unsafe-inline` or `unsafe-eval`.
Development removes HSTS and adds only the loopback HTTP/WebSocket plus inline
style/eval allowances needed by Vite HMR.
Both modes add the exact validated `LINEX_PUBLIC_MANAGER_URL` origin to
`connect-src`; no wildcard host or port is introduced.

Both applications emit `X-Frame-Options: DENY`, `X-Content-Type-Options:
nosniff`, `Referrer-Policy: no-referrer`, restrictive `Permissions-Policy`,
`X-XSS-Protection: 0`, `Cross-Origin-Opener-Policy: same-origin`, and
`Cross-Origin-Resource-Policy: same-site`. Production emits
`Strict-Transport-Security: max-age=31536000` without `includeSubDomains` or
`preload`. Documents, errors, redirects, and APIs are `no-store`.
Adapter-node applies immutable caching only after it resolves an existing
fingerprinted `/_app/immutable/` UI asset; hook-handled missing immutable paths
remain `no-store`.

Traefik may duplicate/normalize the exact approved HSTS value at a future
production TLS edge, but it must not broaden CSP, HSTS domain scope, or cache
policy. Forwarded scheme and TLS trust remain governed by ADR-0005.

## Manager UI component and asset policy

ADR-0013 applies official shadcn-svelte registry components to every Manager UI
route. Tailwind CSS is compiled into fingerprinted application assets; Inter
font files and Lucide icons are bundled from exact-pinned packages. Production
does not fetch a component registry, font CDN, icon CDN, or runtime stylesheet,
so the existing `style-src 'self'` and `font-src 'self'` policy remains intact.
Native shadcn select compositions provide organization and role selection
without overlay-positioning style injection. Repository checks reject authored
route-local style blocks and raw button/input/select/textarea controls, and the
built-server test remains authoritative for emitted CSP and local asset paths.

## M2.3–M2.5 behavior and later extension rules

- M2.3 user suspension updates user state, calls the transaction-compatible
  user-wide revocation seam, and appends required audit atomically inside the PostgreSQL adapter.
- Organization suspension preserves the global session and access to other
  organizations; it denies the affected tenant through current authoritative
  membership/org state.
- M2.4 role and membership changes do not put authority in or terminate the
  global session. They increment the durable organization authorization
  generation in the same transaction; future caches and SSE streams compare
  that generation and fully reauthorize. M2.4 implements neither a cache nor
  SSE and never relies on a process-local broadcast or `LISTEN/NOTIFY`.
- M2.5 object/subscription seams reload current persistence-derived ownership
  and authority after revocation, but add no actual object download or SSE
  route. The Viewer project response is a distinct source-free type.
- Every role route is under the same central cookie/Origin/JSON/CSRF boundary.
  Ordinary routes reconstruct current Owner authority; admin routes reconstruct
  current numeric-ID allowlist authority with explicit organization scope and
  bounded reason. Generated client types and UI state grant no authority.
- No M2.4 project-role UI is rendered before M3.4 supplies product-created
  projects. The existing no-project state remains truthful and contains no
  fixture-only or hidden authorization control.
- Current-browser privilege/security changes rotate the current session.
  Identity-wide compromise or suspension revokes every session.
- M2.3 records its suspension and administration events in the minimum
  append-only audit foundation. M9.4 expands the audit browsing/export product,
  while M3.4 and M9.6a own deletion/recovery/purge; raw credentials and CSRF
  values never become audit metadata.
- ADR-0016/M2R replaces database routine calls used by session, identity,
  tenancy, and authorization paths with explicit Rust-owned adapter
  transactions. This changes neither cookie/session semantics nor public
  errors: existing browser and concurrency tests are parity requirements.

## Verification commands

Use the narrow tests while editing, then the complete repository gates:

```console
cargo test -p linex-manager --test browser_session_http_contract --locked
make test-integration
make generate-check
make build-ui
make test-e2e
make compose-smoke
make test
```

The PostgreSQL suite owns deadline, migration, grant, replica, and transaction
races. Manager HTTP tests own parsing, cookie, failure, CSRF/CORS, and response
headers. Repository/UI tests own production CSP, development HMR policy, memory
storage, multi-tab, keyboard, request-ID, and accessibility behavior.
