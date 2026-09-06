# ADR-0009: M2.1 OAuth review remediation

- Status: Accepted
- Date: 2026-09-06
- Deciders: Product owner and implementation owner
- Spec references: Sections 4.1, 4.2, 18, 21, 24–25
- Work packages: M2.1–M2.2

## Context

The independent M2.1 review found that GitHub refuses OAuth token issuance when
the account's primary email is unverified, callback infrastructure failures can
leave `code` and `state` in the browser URL, the successful callback spans three
independent database transactions, the HTTP clients inherit ambient proxies,
rate-limit responses lack retry metadata, protocol-secret clearing is not
compiler-resistant, expired sessions accumulate, and the required HTTP/browser
attack evidence is incomplete.

The successful OAuth-to-session handoff is a security and persistence boundary.
It must not create a temporary browser credential, expose a token, or make a
session usable before the claimed attempt and one-time completion result commit.

## Decision drivers

- Preserve GitHub numeric ID as the only external identity key.
- Preserve exact `read:user user:email` scopes and adapter-local human tokens.
- Keep the final opaque PostgreSQL session format selected by ADR-0008.
- Make authoritative handoff state atomic and replica-independent.
- Scrub the callback URL even when durable failure reporting is unavailable.
- Keep runtime database authority narrower than direct session deletion.
- Represent provider prerequisites and rate-limit recovery truthfully.

## Considered options

### Option A — Patch each transport symptom independently

The callback could always redirect and later cleanup could remove orphan rows.
This is small, but a committed session, incomplete attempt, and absent completion
would remain possible after a partial failure.

### Option B — Introduce a temporary callback credential

A temporary credential could bridge callback failures, but it would duplicate
the final session family and repeat ADR-0008's rejected design.

### Option C — Atomic final-session handoff with clean fallback redirect

One PostgreSQL transaction finalizes the claimed attempt, rotates the presented
prior session, inserts the final session, and stores the non-authorizing
completion result. Only after commit are the final session and completion
cookies emitted. All other callback outcomes use the same one-time completion
store where available. Every callback response redirects to the fixed clean UI
path; a durable-reporting failure is logged with only a request ID and typed
category and redirects without a completion cookie.

## Decision

Select Option C and apply the following related corrections:

- GitHub's documented verified-primary-email requirement is an upstream OAuth
  prerequisite. Linex returns the additive public error
  `oauth_email_verification_required` when GitHub reports it. A verified account
  whose subsequent email snapshot is empty still authenticates but remains
  invitation-ineligible, preserving the defensive race/provider-response state.
- The successful callback handoff is performed through one application port and
  one PostgreSQL transaction. It creates no additional credential class.
- Callback infrastructure failures always use the fixed query-free completion
  redirect and clear the browser-binding cookie. Safe structured diagnostics
  include the request ID and failure category, never the callback URI or values.
- Both GitHub OAuth HTTP clients disable automatic system proxies. Production
  endpoints remain fixed and non-production endpoint injection remains closed.
- Local 429 responses carry a positive bounded `Retry-After` value derived from
  the authoritative PostgreSQL window. A callback rate-limit completion stores
  that safe duration so the UI completion response can expose the same header.
- `ProtocolSecret` uses compiler-resistant zeroization.
- The unreleased schema-v3 migration adds a bounded `SECURITY DEFINER` function
  that deletes only already expired or revoked sessions. Runtime retains no
  direct `DELETE` privilege on `linex.sessions` and receives only `EXECUTE` on
  this exact function. Issuance invokes it opportunistically with a fixed bound.
- M2.1 gains HTTP, persistence, provider, and browser regression coverage for
  the independent review findings. M2.2 still owns renewal, logout, general
  invalidation, security-change rotation, and authenticated-mutation CSRF.

## Consequences

### Positive

- A browser never receives a session whose authoritative handoff is incomplete.
- Callback secrets are removed from the address bar on every response path.
- Provider traffic cannot silently follow ambient proxy configuration.
- Provider prerequisites and rate-limit recovery are actionable without
  exposing provider payloads.
- Expired-session cleanup does not broaden runtime table privileges.

### Negative and residual risk

- GitHub accounts that cannot satisfy GitHub's verified-primary-email
  prerequisite cannot obtain a Linex session; this is now explicit product
  behavior rather than a misleading retry loop.
- If PostgreSQL is unavailable, the clean callback page cannot recover the
  original failure outcome because no browser credential or query value is
  introduced. Operators retain a safe correlated diagnostic.
- Cleanup is opportunistic and bounded, so expired rows may remain between
  session issuances and a backlog larger than one batch needs later invocations.
- A compromised Manager process can still observe live protocol values during
  their required in-memory lifetime, as recorded by ADR-0008.

### Follow-up

- M2.2 extends the same session rows and credential without replacing them.
- Production OAuth registration still requires a manual check that GitHub
  callback wildcard matching is disabled.

## Requirement and verification links

| Requirement or invariant          | Enforcement point                                         | Required test/evidence                                      |
| --------------------------------- | --------------------------------------------------------- | ----------------------------------------------------------- |
| Numeric identity and exact scopes | GitHub adapter and identity repository                    | Provider contract and PostgreSQL concurrency tests          |
| Atomic final session handoff      | OAuth callback finalizer port/PostgreSQL adapter          | Commit/rollback, rotation, and completion integration tests |
| Fixed clean callback              | Manager callback outer handler                            | Failure-injection HTTP/browser tests                        |
| No ambient proxy                  | GitHub HTTP client construction                           | Hostile environment-proxy subprocess test                   |
| Retry metadata                    | PostgreSQL limiter and HTTP error projection              | Threshold and exact `Retry-After` contract tests            |
| Narrow session cleanup            | Schema-v3 function and session issuance                   | Runtime privilege, function abuse, plan, and purge tests    |
| No temporary credential           | Final session plus non-authorizing completion result only | Cookie and `/me` authentication tests                       |

## Compatibility and rollback

The new error code and `Retry-After` header are additive under ADR-0004. The
schema-v3 file remains unreleased and preserves its version, table shapes, and
direct grants while adding one narrowly callable function. Once applied in
production, schema v3 remains forward-only; recovery is a forward fix or
verified restore. Existing M2.1 clients tolerate the additive error enum and
header but will show their generic safe fallback until regenerated.

## Approval

The product owner approved the product/API correction, the bounded database
cleanup authority, and this atomic final-session handoff on 2026-09-06 in direct
response to the independent M2.1 review.
