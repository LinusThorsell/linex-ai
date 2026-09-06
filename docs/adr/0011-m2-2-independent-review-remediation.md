# ADR-0011: M2.2 independent review remediation

- Status: Accepted
- Date: 2026-09-06
- Deciders: Product owner and implementation owner
- Spec references: Sections 4.2, 5.3, 18, 21.1, 24–26
- Work packages: M2.2–M2.3

## Context

The independent M2.2 review found two session-revocation races, two Manager UI
browser-policy gaps, and two omissions in the generated API contract. A
revocation transaction can begin before a later issuer or rotator, then reuse
its older transaction timestamp after acquiring the serialization lock. The
session constraint correctly rejects that timestamp, but the resulting rollback
can leave the later session active. Separately, the bounded M2.1 purge function
deletes every revoked row immediately, including rotation ancestors that a
request authenticated with the old credential still needs in order to revoke a
committed replacement.

The SvelteKit CSP permits only `self` in production and fixed 127.0.0.1
development sources even though accepted configuration permits the Manager at
an exact different-port origin. The UI hook also marks every
`/_app/immutable/` response as immutable, while adapter-node serves existing
fingerprinted assets before the hook; the hook rule therefore primarily gives
missing-asset errors a year-long cache lifetime. Finally, logout's required
CSRF header and authorization-start's persistence-outage response exist at
runtime but are absent from OpenAPI.

These are implementation defects, not reasons to change ADR-0010's opaque
credential, synchronizer-token, host-only-cookie, current-session logout,
pinned inactivity, absolute-expiry, or PostgreSQL-authority decisions.

## Decision drivers

- A later committed issuance or rotation must never make revocation roll back.
- Logout authenticated before rotation must be able to follow committed
  replacement lineage while any replacement can still be active.
- Released migration files and the existing opaque session format must remain
  unchanged.
- CSP must allow only the exact configured Manager origin in addition to the
  existing environment-specific sources.
- Only successful fingerprinted assets may receive immutable caching.
- Generated clients must describe every required request proof and runtime
  failure status.

## Decision

Apply the following corrections without changing the approved M2.2 policy:

- User-wide and current-session revocation sample `clock_timestamp()` only
  after their user/session serialization locks have been acquired, then use
  that single bound value for the revocation timestamp and validity checks.
- Add forward-only schema version 5. It replaces the bounded
  `purge_expired_sessions(integer)` body so rows revoked for rotation remain
  until their shared absolute deadline. Other revoked rows and inactive
  unlinked rows retain bounded opportunistic cleanup. Migrations 3 and 4 remain
  byte-for-byte unchanged.
- The SvelteKit server hook derives a validated HTTP(S) origin from the public
  runtime Manager URL and adds only that exact source to `connect-src` while
  preserving SvelteKit's generated nonces/hashes and the approved development
  HMR sources.
- Every response handled by the SvelteKit hook is `no-store`. Adapter-node's
  built-in successful-asset path remains solely responsible for immutable
  caching of existing fingerprinted assets.
- Logout OpenAPI declares one required 43-character base64url
  `X-CSRF-Token` header. Authorization start declares its runtime 503 response.
  The checked-in contract and TypeScript client are regenerated from the Rust
  annotations.

Barrier-controlled PostgreSQL regressions force the later issuer/rotator to win
before the earlier revocation continues. A rotation/purge/logout regression
proves lineage retention. Built adapter-node response tests cover existing and
missing immutable paths plus same-origin, different-port, and localhost
Manager CSP shapes. HTTP and OpenAPI tests inject authorization-start
persistence failure and assert the required CSRF parameter.

## Consequences

### Positive

- Lock order, rather than transaction start order, determines a valid
  revocation timestamp.
- A live replacement cannot be orphaned merely because opportunistic cleanup
  ran between authentication and logout.
- Accepted Manager/UI origin topologies work without a wildcard CSP source.
- Rolling-deployment missing-asset errors cannot become year-long cached
  failures.
- Generated clients expose the proof and failure cases required by runtime.

### Negative and residual risk

- Rotation ancestors can remain until the common absolute deadline, increasing
  bounded session-table retention for frequently rotated sessions.
- Runtime CSP assembly must preserve the framework-generated policy syntax;
  invalid Manager URL configuration fails closed rather than broadening CSP.
- A request that resumes only after the replacement's absolute deadline may no
  longer find lineage, but no replacement session can still be active then.

## Requirement and verification links

| Requirement or invariant                           | Enforcement point                                       | Required test/evidence                                                                        |
| -------------------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| AUTH-03/T33: immediate replacement-safe revocation | PostgreSQL lifecycle adapter and v5 purge function      | Barrier issuer/revoker and rotator/logout races; rotation/purge/logout test                   |
| OPS-02: forward-only persisted compatibility       | Embedded migration 5 and exact history/readiness checks | Clean, v3, and v4 upgrade; checksum/newer/missing history; catalog/grant checks               |
| SEC-01/T28: exact CSP and safe response caching    | SvelteKit server hook plus adapter-node static handler  | Built responses for all accepted origin shapes and existing/missing immutable paths           |
| API-01/T33: generated contract matches runtime     | Rust `utoipa` annotations and generated client          | Required bounded logout header, authorization-start 503, HTTP failure injection, drift checks |

## Compatibility and rollback

Migration 5 is forward-only and changes only the body of an existing
migration-owned security-definer function. Runtime privileges, tables, columns,
opaque credentials, CSRF values, and public routes are unchanged. Recovery is a
forward fix or verified restore; migrations 3 and 4 must not be edited.

The new OpenAPI header parameter documents an already mandatory runtime input,
and the 503 response documents existing runtime behavior. They correct the
contract without broadening authority. The CSP adds only one validated exact
origin already selected by the UI client.

## Approval

The product owner accepted the independent M2.2 findings and requested their
remediation on 2026-09-06. This ADR records the smallest complete corrections
that preserve the previously approved M2.2 decisions.
