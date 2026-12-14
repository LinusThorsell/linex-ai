# ADR-0039: Discover GitHub installations before selection

- Status: Proposed implementation
- Date: 2026-12-14
- Spec references: §§4.1–4.2, 4.4, 8.1, 10.1, 15.1, 17–18, 24–25
- Extends: ADR-0018 and ADR-0036

## Context

An organization Owner currently copies an Installation ID out of a GitHub
settings URL before starting App consent. GitHub already provides an installation
catalog scoped to the current App user authorization. The App ID in deployment
configuration identifies the shared GitHub App. One App can have different
installations across personal and organization accounts.

The catalog endpoint includes read-only collaborators. A catalog entry alone
cannot establish that the actor can delegate a repository grant to Linex.

## Decision

Add an organization-scoped discovery action to GitHub connections. It uses
the existing GitHub App OAuth callback and a single-use discovery attempt with
distinct browser proof and credential binding. The attempt pins the initiating
Linex actor, numeric GitHub identity, organization, access path and configured
App. It expires on database time and supports polling across replicas. Owner
and audited platform-admin routes recheck current authority before each
provider request, result publication and read.

After consent, the GitHub adapter exchanges the code in memory and checks
`/user` against the pinned numeric identity. It reads a complete bounded
`/user/installations` catalog for this App and filters suspended installations
and installations that grant access to all repositories. For each eligible
installation, it uses the App-user repository catalog to check that GitHub
reports administration access on at least one selected repository. Partial
or rate-limited catalogs surface a retryable failure.

Linex stores a short-lived catalog of verified display labels and routing
identifiers. The browser never receives an App user token, refresh token,
authorization code, verifier or raw provider response. The catalog belongs to
the actor who started discovery. Its entries guide selection and cannot
create or modify a connection.

When an Owner chooses an installation, Linex starts the existing ADR-0018
authorization for that exact installation. GitHub may redirect immediately
when consent is already present. The existing connection path independently
verifies the selected installation and the actor's current repository
administration authority before writing a connection. Older direct-ID
clients and existing connection refresh continue through the established API.

A dedicated forward migration stores discovery attempts, expiry, fences,
and catalog results with tenant and actor isolation. It extends the existing
App/user rate budget to admit only a currently authorized discovery attempt.
Recoverable browser protocol ciphertext follows the key-version accounting,
rotation and retirement rules in ADR-0036. Provider credentials remain
ephemeral. The setup URL and browser-provided identifiers confer no authority.

## Alternatives

- A deployment-level Installation ID would bind multiple organizations to one
  installation and bypass the per-organization selection model.
- A GitHub App setup URL can provide a routing hint after installation. It
  does not list existing installations or confirm repository administration.
- Applying the first discovery snapshot directly at selection would require
  new rules for delayed grant freshness and lifecycle invalidation. Reusing the
  existing authorization path keeps the current ownership check at the point
  where Linex creates the connection.

## Verification

| Requirement | Evidence |
| --- | --- |
| §§4.1, 10.1 and ADR-0018 | Adapter contract for exact numeric identity, App binding, selected repositories, admin access, bounded pages and throttling |
| §§4.2, 4.4 and 24 | Expired, replayed, forged and cross-actor browser attempts; tenant and admin isolation; absence of credentials from DTOs and logs |
| §§15.1 and 17 | Durable fencing across replicas and key lifecycle for pending browser material |
| §§8.1, 18 and 25.6 | Generated API contract and keyboard-accessible consent, choose, empty, retry and success flows |
| §6.3 | Clean and upgrade migrations, runtime-role RLS and database-boundary checks |

## Rollout

Sequence the forward migration after the in-progress Codex execution
credential package. Run an explicit migrator before deploying the new
Manager. The current live-provider setup and published direct-ID connection
route can continue until discovery has passed its contract and isolation
checks.

[GitHub App installation and repository catalogs](https://docs.github.com/en/rest/apps/installations#list-app-installations-accessible-to-the-user-access-token)
