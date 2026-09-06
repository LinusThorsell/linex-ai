# GitHub OAuth identity

M2.1 uses a GitHub OAuth App as the only human sign-in provider. This credential
family is strictly separate from the GitHub App that will later own repository
integration. Human OAuth requests exactly `read:user user:email`; it never asks
for `repo`, an administrative scope, or `offline_access`.

## Current GitHub protocol facts

The following behavior was verified against GitHub's official documentation on
2026-09-06:

- [Authorizing OAuth apps](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps)
  documents the authorization-code flow, a ten-minute authorization-code
  lifetime, unguessable `state`, PKCE `code_challenge`/`code_verifier`, and
  `code_challenge_method=S256`; the `plain` PKCE method is not supported. It also
  documents JSON token responses when `Accept: application/json` is sent and
  comma-separated granted scopes in the response `scope` field. It also lists
  `unverified_user_email` when GitHub will not issue a token because the
  account's primary email is unverified. Linex maps only that exact provider
  code to `oauth_email_verification_required`; other token errors remain
  non-reflecting invalid/unavailable-provider failures.
- [Scopes for OAuth apps](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps)
  defines `read:user` as profile-read access and `user:email` as email-read
  access. GitHub reports the token's actual normalized scopes in
  `X-OAuth-Scopes`; users can grant less than requested, and broader scopes can
  normalize away narrower ones. Linex therefore requires the reported set to
  equal those two scopes on the token, profile, and email responses. Any missing
  scope or additional repository, organization, administrative, package,
  workflow, gist, notification, project, or offline scope fails sign-in.
- [Get the authenticated user](https://docs.github.com/en/rest/users/users#get-the-authenticated-user)
  returns the account's numeric `id` and mutable `login`/profile fields. GitHub
  separately describes the numeric account ID as durable while login can
  change. Linex authenticates only by the positive numeric ID.
- [List email addresses for the authenticated user](https://docs.github.com/en/rest/users/emails#list-email-addresses-for-the-authenticated-user)
  requires `user:email` and returns `email`, `verified`, and `primary`. Linex
  ignores every unverified row. Because GitHub has already enforced its
  verified-primary prerequisite at token exchange, a later empty verified-email
  snapshot is treated as a defensive race/provider state: the numeric identity
  authenticates but remains invitation-ineligible.
- [Creating an OAuth app](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/creating-an-oauth-app)
  documents registration, callback URLs, and that expiring access tokens are
  enabled by default for newly created apps. The authorization guide states
  that expiring tokens last eight hours and may include a refresh token lasting
  six months without use. Linex neither requests `offline_access` nor refreshes
  a token: it discards any access and refresh token immediately after the two
  bounded discovery calls.
- [Redirect URL rules](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#redirect-urls)
  now support an optional wildcard mode. With wildcard matching disabled, the
  callback must match exactly; wildcard matching broadens subdomain and path
  matching and GitHub recommends disabling it when unnecessary. Linex always
  sends its exact configured callback and requires wildcard matching to be off.
- [REST API versions](https://docs.github.com/en/rest/about-the-rest-api/api-versions)
  lists `2026-03-10` as supported and requires the `X-GitHub-Api-Version`
  header. M2.1 pins that exact value.

These observations are compatibility inputs, not permission to silently adapt.
Recheck the official pages and update provider contracts before changing a
scope, endpoint, callback rule, token shape, or REST version.

## Register a production OAuth App

Create a dedicated OAuth App under the production operator's GitHub
organization. Do not reuse the future Linex GitHub App or another product's
OAuth registration.

1. In GitHub, open **Settings → Developer settings → OAuth Apps → New OAuth
   App**.
2. Set the homepage to the public HTTPS UI origin.
3. Set the authorization callback URL to exactly
   `https://<public-host>/api/v1/auth/github/callback`, matching
   `LINEX_PUBLIC_URL`.
4. Disable callback wildcard matching. Do not enable Device Flow.
5. Leave expiring access tokens enabled. Linex safely accepts the additive
   expiry fields and immediately destroys both access and refresh tokens.
6. Generate a client secret, place it in the deployment secret store as a
   regular owner-readable file, and record the non-secret client ID.

The production UI and Manager may remain independently deployed services, but
their public routes must share one HTTPS hostname in M2.1. Route `/api/*` to the
Manager and UI paths to SvelteKit. This permits `__Host-` host-only SameSite
cookies without a broad Domain attribute. Different ports are supported only in
development/test.

Configure the Manager service:

```text
LINEX_ENVIRONMENT=production
LINEX_PUBLIC_URL=https://linex.example.com
LINEX_UI_URL=https://linex.example.com
LINEX_GITHUB_OAUTH_CLIENT_ID=<non-secret-client-id>
LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE=/run/secrets/github_oauth_client_secret
LINEX_GITHUB_API_VERSION=2026-03-10
```

Production fixes the provider origins to `https://github.com/login/oauth/authorize`,
`https://github.com/login/oauth/access_token`, and `https://api.github.com/`.
Do not set `LINEX_GITHUB_OAUTH_MODE` or any OAuth endpoint override in
production. Configuration rejects fake mode, arbitrary endpoints, insecure
origins, cross-host public/UI URLs, a non-`__Host-` session cookie, a cookie
Domain, and an unpinned REST version.

The scopes are compiled into the provider adapter and are not deployment
settings. Verify that GitHub's authorization screen shows only profile-read and
email-read access. A live smoke is useful after registering or rotating the
OAuth App, but remains an explicit manual test against a dedicated non-production
deployment. It must not run in CI or place real credentials in this repository,
shell history, command arguments, screenshots, or captured traces.

## Local behavioral fake

`make dev` enables the behavioral OAuth fake by default with a generated
synthetic client secret. The browser reaches its one reviewed loopback port as
`github-oauth.localhost`; the Manager reaches token/profile/email endpoints over
a separate internal network. Host-only Manager cookies therefore never travel
to the fake. The older `fake-github` WireMock service remains availability-only
for future provider-port work.

The non-production-only injection settings are:

```text
LINEX_GITHUB_OAUTH_MODE=fake
LINEX_GITHUB_OAUTH_AUTHORIZE_URL=http://github-oauth.localhost:18081/authorize
LINEX_GITHUB_OAUTH_TOKEN_URL=http://github-oauth-fake:8080/token
LINEX_GITHUB_OAUTH_API_URL=http://github-oauth-fake:8080/
```

The fake validates the exact authorization request and PKCE verifier, issues a
one-use synthetic code/token, and serves bounded profile/email responses. It is
a focused M2.1 behavioral fixture, not GitHub conformance evidence. No real
GitHub credential enters local defaults or CI.

## Credential and session lifecycle

State, browser binding, PKCE verifier, authorization code, completion verifier,
and session verifier are generated from operating-system cryptographic
randomness. PostgreSQL stores only domain-separated hashes for state, browser
binding, completion, and session values. The plaintext PKCE verifier is the only
persisted protocol secret; it exists for at most ten minutes while an attempt is
pending and is cleared by the atomic claim before provider calls.

The provider access token exists only in zeroizing adapter memory while fetching
`GET /user` and the bounded pages of `GET /user/emails`. It cannot cross the
application port. Any returned refresh token is also zeroized without use. No
OAuth token is stored in PostgreSQL, object storage, browser storage, a session,
an audit-style record, or an API response.

The callback's successful handoff finalizes the claimed attempt, rotates any
presented prior session, inserts the final-format session, and inserts the
non-authorizing completion result in one PostgreSQL transaction. Only after
that commit does the Manager emit either cookie. There is no temporary callback
credential. Every callback failure—including persistence or randomness
failure—clears the browser-binding cookie and returns the same fixed query-free
UI redirect; if a completion result cannot be stored, the browser receives no
completion cookie and operators receive only a safe request ID plus typed
failure category.

The GitHub token and API HTTP clients ignore ambient proxy environment
variables, reject redirects, and retain their fixed production origins. This
prevents a deployment-level proxy variable from silently receiving OAuth
credentials.

M2.1 issues the final-format opaque PostgreSQL-backed session needed by the
read-only `/api/v1/me` projection and rotates a presented prior session during
the atomic successful login handoff. M2.2 extends those rows in place: it pins
the effective inactivity duration, renews at the approved bounded threshold,
never extends the thirty-day absolute deadline, adds committed current logout,
user-wide and current-session rotation primitives, and binds a synchronizer
CSRF token to every new session. Schema-v3 sessions are invalidated during the
version-4 migration and require a new login. See
[browser sessions and request security](browser-security.md).

M2.3 adds an active-user check to identity refresh and final session issuance
under the same one-user serialization boundary used by user suspension. A
login racing suspension either commits first and its new session is revoked by
the suspension transaction, or observes the suspended account and returns the
safe `account_suspended`/403 outcome without issuing a usable session. A later
reactivation preserves identity and memberships but requires a fresh OAuth
login; no prior session is revived.
