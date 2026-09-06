# ADR-0008: GitHub OAuth identity and minimum session boundary

- Status: Accepted
- Date: 2026-09-05
- Deciders: Product owner and implementation owner
- Spec references: Sections 4.1, 4.2, 4.5, 18–19, 21, 24–25
- Work packages: M2.1–M2.3
- Amendment: ADR-0009 supersedes the verified-primary-email and callback-finalization details below.

## Context

M2.1 must make GitHub OAuth the only human login, discard its human access
token after identity discovery, and show an authenticated no-organization-access
screen. M2.2 owns the full opaque-session lifecycle, logout, invalidation, and
authenticated-request CSRF protections. Completing M2.1 with a temporary browser
credential would create an unsafe credential family or leave the browser result
unauthenticated.

The foundation configuration also combines GitHub OAuth and the future GitHub
App into one all-or-nothing family. Those integrations have different
permissions and credential lifecycles. OAuth is global pre-authentication state,
so its persistence cannot require an organization context, while existing tenant
RLS must remain unchanged.

## Decision drivers

- Authenticate only by GitHub's stable numeric user ID.
- Request and accept only the identity scopes `read:user` and `user:email`.
- Prevent login CSRF, callback replay, open redirects, and provider credential
  forwarding across replicas.
- Never persist or expose a human OAuth access or refresh token.
- Converge simultaneous first logins without merging users by mutable metadata.
- Meet the authenticated browser outcome without implementing M2.2 wholesale.
- Keep GitHub protocol and PostgreSQL details out of domain/application types.

## Considered session-boundary options

### Option A — Identity result behind `SessionIssuer`, browser completion in M2.2

This preserves a strict package boundary but cannot honestly satisfy M2.1's
authenticated no-access screen.

### Option B — Temporary login-completion credential

A narrowly scoped temporary credential either fails to sustain an authenticated
page or becomes a disposable session that M2.2 must replace. It adds an
unnecessary credential class.

### Option C — Minimum final-format server-side session

M2.1 issues and validates the final opaque PostgreSQL-backed session format for
the read-only self endpoint. M2.2 extends its lifecycle rather than replacing it.

## Decision

Select Option C.

M2.1 implements cryptographically random opaque session issuance, rotation at
successful authentication, server-side hash storage, seven-day inactivity and
thirty-day absolute expiry checks, secure host-only cookies, and authentication
of the read-only self endpoint. It does not extend `last_seen_at`; the initial
inactivity deadline therefore remains a conservative fixed seven days until
M2.2 adds sliding renewal.

M2.2 retains ownership of renewal, logout, general invalidation, privilege-change
rotation, membership/security revocation, authenticated mutation endpoints, and
their CSRF system. M2.1 adds no authenticated mutation.

Production exposes the independently deployable Manager and UI behind one
HTTPS hostname, with path routing separating `/api/v1` from UI routes. This
preserves the service boundary while allowing the session to use a host-only
`__Host-` cookie without broadening its scope to sibling subdomains. Development
uses the same `localhost` hostname on separate ports; the behavioral provider
uses `github-oauth.localhost` so browser cookies are not sent to it.

A separate five-minute, single-use completion-result cookie may convey a safe
OAuth outcome to the UI. It authorizes no Linex data or operation and cannot
authenticate the self endpoint; it is not a temporary session.

GitHub OAuth and GitHub App configuration and implementation are separate typed
families. M2.1 introduces a `linex-provider-github` adapter for OAuth. Future App
code may share that outer crate but must use separate internal clients,
credentials, types, and permission tests. M2.1 adds no App behavior.

Production authorization and token origins are fixed to `https://github.com` and
the REST origin to `https://api.github.com`; redirects are disabled. Explicit
fake endpoints are accepted only in development/test. The REST API version is
pinned to `2026-03-10` for this package.

OAuth attempts, completion results, identities, verified-email snapshots,
sessions, and pre-authentication rate limits are global tables without tenant
RLS because they exist before organization selection and a user may belong to
multiple organizations. Access is confined to narrow adapter methods; the raw
pool remains private. Existing tenant RLS is unchanged.

State and browser-binding values are random and persisted only as hashes. The
short-lived PKCE verifier is persisted only while an attempt is pending so any
Manager replica can complete it, then cleared by the atomic callback claim.
Attempts are one-time and expire after ten minutes.

The GitHub access token is confined to the provider adapter's bounded,
zeroizing memory while it calls the authenticated-user and user-email endpoints.
Neither it nor a refresh token can cross the adapter port or be stored.

GitHub numeric IDs use positive PostgreSQL `bigint` values. Login and display
name are mutable display metadata. Verified emails are replaced transactionally,
retain bounded original and normalized forms, are not globally unique, and
never authenticate. As amended by ADR-0009, GitHub's verified-primary-email
token prerequisite is surfaced explicitly; an account for which GitHub already
issued a token but whose later email snapshot is empty authenticates but remains
ineligible for invitation/linking. Contradictory or malformed provider identity
or verified-email data fails the login safely rather than committing an
ambiguous snapshot.

Avatar URLs are omitted in v1 to avoid third-party tracking, CSP expansion, and
premature image proxy/SSRF behavior.

## Consequences

### Positive

- M2.1 delivers a genuinely authenticated browser path without a throwaway
  credential design.
- M2.2 can extend the same session table and cookie format.
- OAuth cannot silently inherit future repository permissions or App secrets.
- Multi-replica correctness comes from PostgreSQL rather than process affinity.
- Mutable or ambiguous email/profile data cannot change account identity.

### Negative and residual risk

- M2.1 owns a deliberately small subset of session behavior earlier than the
  milestone table originally implied.
- Until M2.2, active requests do not slide the inactivity deadline and there is
  no user logout endpoint.
- GitHub account/provider compromise remains an upstream identity risk.
- Database and process compromise can expose pending PKCE verifiers or live
  access tokens during their bounded protocol lifetime.

## Verification

- Provider contracts assert PKCE S256, exact scopes, fixed origins, disabled
  redirects, bounded responses, hostile response handling, and token redaction.
- PostgreSQL integration tests prove clean and version-2 upgrade migrations,
  exact grants, no OAuth-token column, replay-safe claims, snapshot replacement,
  and concurrent first-login convergence.
- HTTP and browser tests cover binding/state mismatch, replay, fixed redirects,
  secure cookie behavior, completion consumption, authenticated self response,
  and accessible login/no-access screens.
- Production configuration tests reject fake/arbitrary endpoints and prove OAuth
  can be configured without GitHub App credentials.

## Compatibility and rollback

Schema version 3 is forward-only. M2.1 binaries require version 3 and pre-M2.1
binaries reject it, so deployment stops Manager replicas, applies the explicit
migration, verifies it, then starts the new binary. Recovery after migration is
a forward fix or verified restore, never history rewriting or an automatic down
migration. Public API additions remain under `/api/v1` and generated clients are
updated deterministically.

## Approval

The product owner approved the minimum final session boundary, the first pinned
Playwright browser slice, the provider/configuration separation, and this M2.1
implementation direction in the planning discussion on 2026-09-05.
