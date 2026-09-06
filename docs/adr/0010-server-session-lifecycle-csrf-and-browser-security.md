# ADR-0010: Server session lifecycle, CSRF, and browser security

- Status: Accepted
- Date: 2026-09-06
- Deciders: Product owner and implementation owner
- Spec references: Sections 4.2, 18, 19, 21.1, 24, and 25
- Work packages: M2.2–M2.6

## Context

ADR-0008 and ADR-0009 established the final opaque browser credential, hash-only
session lookup, PostgreSQL-backed rows, secure host-only cookies, and an atomic
OAuth-to-session handoff. M2.2 must extend that session family with sliding
inactivity renewal, committed logout, general invalidation, security-change
rotation, reusable authenticated browser requests, central CSRF enforcement,
and browser response headers. It cannot introduce JWTs, refresh tokens,
temporary credentials, replica-local authority, or membership claims in a
session.

The M2.1 row stored deadlines but not the inactivity duration used to calculate
them. A rolling deployment could therefore renew one session under different
configuration. M2.1 also accepted a non-production cookie Domain setting even
though rendering was always host-only. Both ambiguities must close before later
tenant APIs depend on this boundary.

## Decision drivers

- PostgreSQL remains the single session authority across Manager replicas.
- Revocation must be visible immediately and renewal must never revive a
  revoked or expired session.
- A seven-day inactivity deadline slides with bounded write frequency; the
  thirty-day absolute deadline never moves.
- Every cookie-authenticated unsafe browser route must receive CSRF enforcement
  by composition, not handler convention.
- Browser-facing failures must distinguish invalid authentication from
  infrastructure failure without becoming an oracle.
- M2.3–M2.4 need a narrow transaction-compatible revocation seam without access
  to the raw SQLx pool.
- Production CSP must not require `unsafe-inline`; development must retain Vite
  HMR through explicit local allowances.

## Considered CSRF designs

### Per-session synchronizer token

Generate 32 bytes with operating-system cryptographic randomness, bind the
value to one session row, return it only from an authenticated `no-store`
endpoint, keep it in UI memory, and require its canonical base64url form in
`X-CSRF-Token` for unsafe methods. Rotation creates a new value. Verification is
constant-time.

The recoverable bytes are stored directly in the session row. This value is not
an authentication credential: it cannot locate or authenticate a session,
cannot be used without the browser's separate HttpOnly credential, and is read
only after hash-based session authentication. Access remains inside the trusted
Manager persistence adapter under the existing narrowly scoped runtime role.
It is nevertheless sensitive defense-in-depth state and is excluded from logs,
errors, URLs, tracing, examples, snapshots, and persistent browser storage.

### Session-bound signed double-submit token

This avoids recoverable database state but introduces a signing-key lifecycle,
key rotation semantics, and another verifiable browser value. It gives no
useful availability advantage because every request must already consult
PostgreSQL for the authoritative session.

### Random readable cookie with a session-row hash

This retains database state and exposes another cookie to JavaScript. Cookie
injection and duplicate-cookie parsing add complexity without improving the
selected synchronizer-token model.

## Decision

Select the per-session synchronizer token and the following complete policy.

### Session persistence and renewal

Schema version 4 extends `linex.sessions` in place with:

- `inactivity_timeout_seconds integer`, pinned at issuance in the range
  1–604800;
- `csrf_token bytea`, exactly 32 bytes for every M2.2 session;
- `revocation_reason text`, restricted to `current_logout`, `rotation`,
  `user_wide`, or `schema_upgrade`;
- `replaced_by_session_id uuid`, a self-reference used only for rotation
  lineage and logout/rotation race handling.

`last_seen_at` is the renewal timestamp; another renewal column would duplicate
the same invariant. Revocation reason and replacement linkage are retained
because they directly support deterministic concurrency and later audit
translation. No IP address, User-Agent, membership, role, organization, or
platform-admin authority is stored in the session.

An authenticated request locks the hash-matched row and compares deadlines to
PostgreSQL `transaction_timestamp()`. A session is valid only when both
deadlines are strictly greater than database time and it is not revoked. The
renewal threshold is exactly:

```text
min(24 hours, pinned inactivity timeout / 4)
```

At or beyond that threshold, the same transaction sets `last_seen_at` to
database transaction time and `inactivity_expires_at` to the lesser of database
time plus the pinned inactivity timeout or `absolute_expires_at`. Requests
before the threshold perform no update. The absolute deadline never changes.
The cookie already lasts only until the absolute deadline, so an inactivity
renewal does not emit a replacement cookie.

Issuance, OAuth handoff, rotation, and user-wide invalidation serialize on the
exact user row. Runtime lacks `UPDATE` on `linex.users`, so migration 4 exposes
only `linex.lock_session_user(uuid)`: a fixed-search-path, migration-owned,
`SECURITY DEFINER` function that can lock one existing user and returns only a
boolean. Public execution is revoked and only `linex_runtime` receives execute.
This preserves exact table grants while preventing issue/rotation/invalidation
races. Authentication and current logout serialize on session row locks.

Current-session rotation inserts the replacement with a new verifier and CSRF
token, preserves the old absolute deadline and pinned inactivity duration, and
revokes/links the old row in one transaction. The replacement cookie is emitted
only after commit. Logout follows a bounded committed replacement chain, so a
race either prevents rotation or revokes the replacement. User-wide revocation
serializes with issuance and rotation and is available only as an internal
port. Multiple simultaneous sessions remain allowed; M2.2 has no session-device
screen and no public log-out-all endpoint.

Schema-v3 sessions are invalidated by migration 4 with reason
`schema_upgrade`; their new policy/CSRF fields remain null and they require a
new login. Linex was not publicly launched, making this simpler and safer than
lazy token initialization. Migration 3 remains unchanged.

### Session state machine

```text
OAuth success / internal issue
            |
            v
       ACTIVE, valid ------------------+---------------------+
          |    ^                       |                     |
  before  |    | eligible atomic       | current logout      | user-wide revoke
threshold |    | renewal               |                     |
  no write|    +-----------------------+                     |
          |                                                  |
          | rotate (one transaction)                         |
          +--> REVOKED(rotation) --> ACTIVE replacement      |
          |                              |                   |
          |                              +--> logout --------+
          |                                                  |
          +--> logical expiry (deadline <= database time)    |
                                                             v
                                                      REVOKED / EXPIRED
                                                             |
                                                  bounded opportunistic purge
                                                             v
                                                          DELETED
```

Unknown, malformed, expired, and revoked credentials all produce the same
public 401. A confirmed malformed/invalid credential clears the exact session
cookie; a missing credential has nothing to clear. Database unavailability
produces safe 503 and never clears the cookie. Logout returns 204 and clears the
cookie only after invalidation commits. Repeated or raced logout returns 401;
invalid Origin/CSRF returns the single 403 `csrf_validation_failed` response.

### Browser request and CSRF boundary

Cookie-authenticated routes are composed under one Axum middleware boundary.
It accepts exactly one configured session cookie, bounds aggregate cookie bytes
and pair count, enforces the canonical 43-character unpadded base64url encoding
of 32 bytes, hashes the credential, performs one authoritative authenticate and
conditional-renew operation, and injects typed user/session context. Cookies,
Axum headers, SQLx, and provider types do not enter application types.

Every method other than GET, HEAD, and OPTIONS is unsafe. After authentication,
the same middleware requires:

- exactly one `Origin`, equal byte-for-byte to the configured UI origin;
- exactly one `Content-Type`, limited to `application/json` with at most the
  single `charset=utf-8` parameter;
- exactly one `X-CSRF-Token`, canonical unpadded base64url for 32 bytes and
  constant-time equal to the authenticated session token;
- when present, exactly one `Sec-Fetch-Site` with `same-origin` or `same-site`.

Missing or `null` Origin, duplicates, malformed/oversized tokens, cross-site
Fetch Metadata, and form-compatible content types fail identically. Credentialed
CORS allows only the exact configured origin, named methods and headers, and no
wildcard. SameSite=Lax is defense in depth, not the primary CSRF control.

OAuth callbacks and the non-authorizing completion shuttle remain on the public
authentication router. Their browser-initiated POST operations keep their
separate exact-Origin protocol and are not accidentally subjected to session
CSRF. Future non-browser authentication must use a separate router boundary and
must not be silently exempted inside cookie middleware.

### Cookie and client binding policy

Session cookies are host-only in every environment. Any nonempty
`LINEX_SESSION_COOKIE_DOMAIN` is rejected. Production requires the configured
name to begin `__Host-`, `Secure`, `Path=/`, HttpOnly, and SameSite=Lax;
development/test use the same host-only, HttpOnly, Path, and SameSite policy
without Secure when explicitly permitted. Issuance and clearing use the same
name, path, host-only scope, SameSite, HttpOnly, and Secure attributes; clearing
adds `Max-Age=0` and an epoch `Expires` value.

IP address and User-Agent are not authorization bindings. Mobile networks, NAT,
trusted proxies, and browser upgrades make them unreliable. Safe audit/anomaly
metadata remains deferred to M2.6.

### Browser response headers

| Header                         | Manager API                                                                       | SvelteKit UI production                                                                                                                  | SvelteKit UI development                                                                                                     | Traefik                                                                                                    |
| ------------------------------ | --------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `Content-Security-Policy`      | `default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'` | SvelteKit `auto`; self-only resource directives, `frame-ancestors 'none'`, `upgrade-insecure-requests`; no `unsafe-inline`/`unsafe-eval` | same baseline without upgrade; scoped loopback HTTP/WebSocket, `unsafe-eval` scripts and `unsafe-inline` styles for Vite HMR | must not broaden or replace app CSP                                                                        |
| `X-Frame-Options`              | `DENY`                                                                            | `DENY`                                                                                                                                   | `DENY`                                                                                                                       | optional exact duplication only                                                                            |
| `X-Content-Type-Options`       | `nosniff`                                                                         | `nosniff`                                                                                                                                | `nosniff`                                                                                                                    | optional exact duplication only                                                                            |
| `Referrer-Policy`              | `no-referrer`                                                                     | `no-referrer`                                                                                                                            | `no-referrer`                                                                                                                | optional exact duplication only                                                                            |
| `Permissions-Policy`           | restrictive empty allowlist for unused capabilities                               | same                                                                                                                                     | same                                                                                                                         | must not broaden                                                                                           |
| `Strict-Transport-Security`    | production `max-age=31536000`                                                     | production `max-age=31536000`                                                                                                            | absent                                                                                                                       | edge may normalize the same value after TLS; no `includeSubDomains` or `preload` without topology approval |
| `X-XSS-Protection`             | `0`                                                                               | `0`                                                                                                                                      | `0`                                                                                                                          | must not enable legacy filtering                                                                           |
| `Cross-Origin-Opener-Policy`   | `same-origin`                                                                     | `same-origin`                                                                                                                            | `same-origin`                                                                                                                | optional exact duplication only                                                                            |
| `Cross-Origin-Resource-Policy` | `same-site`                                                                       | `same-site`                                                                                                                              | `same-site`                                                                                                                  | optional exact duplication only                                                                            |
| `Cache-Control`                | `no-store`                                                                        | `no-store` for documents/errors; immutable cache only for fingerprinted `/_app/immutable/` assets                                        | same                                                                                                                         | must preserve app value                                                                                    |

The applications own the policy so success, error, redirect, and not-found
responses are covered without depending on a particular proxy. ADR-0005 still
governs TLS and forwarded-metadata interpretation. Traefik may later normalize
the approved HSTS value at the production TLS edge, but it may not invent a
broader domain policy.

## Consequences

### Positive

- Any Manager replica observes renewal and revocation through PostgreSQL.
- Rolling deployments use policy pinned to each issued session.
- CSRF is automatic for the cookie-authenticated router and rotates with the
  session.
- Logout cannot claim success or discard a valid cookie during a database
  outage.
- The global identity session remains independent of future tenant authority.

### Negative and residual risk

- Migration 4 forces a one-time login for every schema-v3 session.
- Recoverable CSRF bytes are visible to the trusted Manager database role and
  process, though they are not authentication credentials.
- Every authenticated request still performs a PostgreSQL transaction and row
  read; this is intentional correctness cost. Only eligible renewal adds a
  write.
- Development CSP is weaker for HMR and must never be used as production
  policy.

### M2.3–M2.6 handoff

- M2.3 user suspension must combine its authoritative user-state update and
  the adapter's transaction-compatible user-wide session revocation in one
  transaction.
- M2.3 organization suspension and M2.4 membership removal/role change must
  deny only the affected tenant context. They do not terminate the global
  identity session; M2.4/M2.5 own authorization-cache and SSE invalidation.
- A security or privilege change applying to only the current authenticated
  browser rotates that current session. An identity-wide compromise, credential
  reset, or user suspension revokes every session.
- M2.6 maps the retained session lifecycle reason/linkage into immutable audit
  events and may add non-authorizing anomaly metadata through a separate ADR.

## Verification

Evidence includes schema-v3→v4 migration and catalog/grant checks; deadline and
threshold boundaries; replica, renewal, logout, rotation, and user-wide races;
cookie/parser and database-outage HTTP contracts; CSRF/CORS attack matrices;
production/development header and CSP checks; real browser logout, keyboard,
multi-tab, storage, and accessibility tests; deterministic OpenAPI/client drift;
and Compose HMR/security smoke.

## Compatibility and rollback

Migration 4 is forward-only. It appends columns, constraints, indexes, one
narrow function, and invalidates old sessions. Rollback is a forward fix or
verified database restore; migration 3 must not be edited. The public API adds
`GET /api/v1/auth/csrf-token`, `POST /api/v1/auth/logout`, 403
`csrf_validation_failed`, and 503 `service_unavailable` behavior under
ADR-0004. The existing opaque cookie format and hash lookup do not change.

## Guidance reviewed

The following authoritative guidance was reviewed on 2026-09-06. Linex's spec
and accepted ADRs remain controlling where they are stricter.

- [OWASP Session Management Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)
- [OWASP Cross-Site Request Forgery Prevention Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)
- [OWASP HTTP Security Response Headers Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/HTTP_Headers_Cheat_Sheet.html)
- [MDN `Set-Cookie`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Set-Cookie)
- [SvelteKit CSP configuration](https://svelte.dev/docs/kit/configuration#csp)

## Approval

The product owner approved the synchronizer-token design, exact renewal
threshold, pinned policy, schema-v3 invalidation, multi-session/current-logout
policy, failure semantics, host-only cookies, client-binding decision, and
development/production header values on 2026-09-06 before implementation.
