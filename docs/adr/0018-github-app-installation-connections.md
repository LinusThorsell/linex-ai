# ADR-0018: GitHub App installation ownership and scoped discovery

- Status: Implementation decision within the approved v1 specification
- Date: 2026-10-26
- Spec references: §§4.1, 4.4–4.5, 5, 6.3, 6.6–6.7, 8.1, 10.1, 15.1, 18–20, 24–25, 32–33
- Work package: M3.3

## Context

An App-authenticated installation lookup proves that the App is installed, not
that the current Linex Owner controls that installation. GitHub explicitly warns
against trusting the setup URL's `installation_id`. Human login tokens must
remain identity-only and discarded. Repository discovery must not require an
installation-wide token, since §10.1 requires every installation token to select
one repository.

## Decision

Keep the human OAuth adapter and App adapter independent. Pin App REST requests
to `2026-03-10`. The App has its own client ID/secret, RSA signing key and webhook
secret; no human-login credential is reused. The App web authorization flow
requests no OAuth scopes. A transient App user token is used only inside the App
adapter to verify `/user` against the current Linex actor's immutable GitHub
numeric ID, verify the requested installation through `/user/installations`, and
discover that user's accessible selected repositories through
`/user/installations/{installation_id}/repositories`. It does not authenticate
the browser, replace the Linex session, or authorize collaboration. It and any
refresh token remain zeroizing adapter-local values and are never persisted,
returned, logged or delivered to workers. A failed/expired flow restarts instead
of persisting a resumable provider token.

The browser starts an organization-bound, expiring, single-use authorization
attempt under existing Owner/scoped-admin authorization and CSRF protection.
Persist hashes of random state/browser binding and the bounded short-lived PKCE
verifier, using the existing encryption foundation for recoverable protocol
material. Claim once before exchanging the code; recheck current actor,
organization and authority before committing. Callback IDs and display names
never confer authority. Never expose the App's global installation list.

The dedicated host-only HttpOnly cookie contains versioned attempt locators,
the random browser binding and the normalized administrative reason when
applicable. Hash its complete canonical encoding, including organization,
connection, operation and reason. A callback cannot switch scope or rewrite
audit meaning by changing cookie fields. It authenticates the current human
session and reauthorizes Owner or scoped-admin access before its atomic claim.
It consumes the cookie and redirects to a fixed UI origin with only canonical
internal locators; provider code and state never reach the UI URL. Admin
completion polling requires a fresh audit reason in its own view.

The encrypted browser material is a version-1 binary envelope containing a
format byte followed by three canonical 43-byte base64url values: PKCE verifier,
state and browser binding. Recovering it for an exact idempotency replay permits
the same pending authorization URL/cookie to be returned without storing their
plaintext. Its credential-type AAD is `git_app_authorization_material`; the
envelope binds organization, connection and immutable protocol-material ID.
Clear recoverable protocol material atomically when claiming or terminating the
attempt. No provider code or token is part of this envelope.

Discovery verifies the installation belongs to the configured App, is not
suspended, and uses selected repositories. Repository snapshots contain only
IDs and bounded safe metadata. Completeness applies to the verified user's
accessible repositories, not all repositories in the GitHub account. An Owner
may delegate only repositories for which GitHub reports that actor's repository
administration permission. Merely being a read-only collaborator must not let a
user delegate the App's write grant to a Linex organization. The adapter reports
that separate actor-authority observation; application policy selects the
administrable repositories and refuses an empty selection. Installation
metadata health cannot substitute for this actor ownership proof. An Owner
can repeat authorization to refresh that selection; missing rows are invalidated
atomically only after a complete successful snapshot. Partial, denied, malformed
or rate-limited discovery never implies an empty installation.

App JWTs use RS256, a 60-second issued-at allowance and at most a ten-minute
lifetime. Subsequent repository checks obtain an installation token with exactly
one numeric repository ID and an explicit operation permission subset. Tokens
are used only inside the adapter and discarded after the operation. Validate
returned scope/permissions/expiry; reject excess scope and never cache or
persist tokens. Health uses metadata read only; capability readiness compares
the verified installation grant against application-owned requirements without
performing test writes. Workflows is excluded unless an explicitly authorized
future operation allows workflow edits. M3.3 introduces no Git write, PR, merge,
worker token delivery or collaboration implementation.

Document the exact App manifest and event subscriptions in a checked-in JSON
artifact. App permission grants follow §10.1; each operation's subset is
application policy, with endpoint names/payloads confined to the adapter.
Unexpected additive response fields are tolerated; incompatible required data
fails safely. HTTP uses fixed GitHub origins, disabled redirects/proxies, bounded
responses/pages/deadlines and safe rate/permission failures.

Use forward migration 10 for organization-owned installation/repository mappings
and connection attempts/observations. Migrations 1–9 remain immutable. Forced
RLS, composite tenant/installation keys, separate audited administration and
Rust-owned authorization, transitions, idempotency and fencing apply. No routine,
trigger, RLS helper or PostgreSQL business service is introduced. Connection
removal is revision-checked logical invalidation; retained history is preserved.

GitHub rate budgets are keyed by configured App/installation identity, including
when that installation has connections in multiple Linex organizations. The
budget contains only coordination metadata, not tenant content. Forced RLS
permits a tenant operation to touch that budget only through its current
authorized connection; all reservations/observations serialize on the same row.
Before ownership has been proved, App user-authorization requests use a separate
App/user budget bound to the initiating actor's current immutable GitHub ID.
An unverified, browser-supplied installation ID cannot reserve, throttle or read
another tenant's installation budget. Likewise, insert the routing-index row
only when verified association commits: an unverified pending connection cannot
observe lifecycle activity for a guessed installation.

A separate minimal routing index contains only App/installation and internal
organization/connection IDs. A sealed, signature-verified lifecycle application
operation may resolve exact installation routes in bounded pages using a new
transaction-local routing mode. That mode has no policy on any other table and
cannot authorize ordinary tenant or administrator access. After resolution,
each invalidation uses an explicit organization-scoped trusted Manager context.
This narrow maintenance path may invalidate a suspended organization's stored
connection too, so later reactivation cannot resurrect removed authority.
Existing active-tenant entry points and their policies remain unchanged.

Use a distinct `github_lifecycle_tenant` context mode for that maintenance path,
bound to the verified App, installation, organization, connection and correlation
identity. Its policies require the corresponding verified routing row. Two
narrow organization policies permit selecting/locking that exact organization
row, including while suspended, with a false UPDATE `WITH CHECK` so the context
cannot mutate the organization. Lock organization before connection, matching
ordinary mutation ordering and avoiding an organization-FK/connection-lock
deadlock. Existing context helper definitions and their ADR-0016 allowlist do
not change; the new modes have no authority on unrelated tables.

M3.3 commits only local lifecycle invalidation and its dedupe/audit records before
acknowledging a delivery. It performs no external provider effect in that request.
Routing pages and individual tenant transactions remain bounded; general
asynchronous event effects and collaboration processing stay in M8.1/Milestone 4.

Migration 10 extends audit actor identity to distinguish an authenticated human
from the trusted Manager. System lifecycle invalidations have a null human actor,
an explicit `manager` actor, organization, connection target, safe reason and
correlation ID. A separate narrow INSERT policy admits only the predefined
GitHub lifecycle audit action in the exact system tenant context. It grants no
audit read/update/delete or general cross-tenant administration path.

M3.3 handles only authenticated installation lifecycle and repository-selection
webhooks needed for immediate invalidation. Validate raw-body HMAC before JSON,
App/installation/repository identity, bounded JSON content and delivery dedupe.
Do not establish ownership or restore readiness from a webhook alone. Removal
and suspension invalidate existing mappings immediately and fence delayed
results. Re-addition requires fresh verified discovery. M3.4 consumes the active
mapping/readiness seam for project lifecycle; M8.1 retains collaboration event
ingestion, raw delivery retention, routing and recurring reconciliation.

## Alternatives and consequences

Trusting a callback or App JWT lookup allows installation-ID spoofing. Adding
repository scopes to human login violates §4.1. An installation-wide discovery
token violates §10.1. A signed installation event alone does not prove the
current browser actor's access to an existing installation. The separate,
transient App authorization flow follows GitHub's documented ownership check
and avoids all four problems, at the cost of repeating consent for refresh.

The application retains bounded durable connection operations and database-time
leases/fences from M3.2 rather than introducing the Milestone 4 job/outbox system.
Shared rate observations are conservative across replicas; no in-memory state
is authoritative. Project enablement, branch rules, settings and collaboration
remain in their assigned packages.

## Protocol sources

Reviewed official documentation on 2026-10-26:

- [Setup URL and installation-ID spoofing](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/about-the-setup-url)
- [App user authentication](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/authenticating-on-behalf-of-a-user)
- [App and installation-token endpoints](https://docs.github.com/en/rest/apps/apps?apiVersion=2026-03-10)
- [User installation and repository discovery](https://docs.github.com/en/rest/apps/installations?apiVersion=2026-03-10)
- [Webhook events](https://docs.github.com/en/webhooks/webhook-events-and-payloads)

## Verification and approval status

The [M3.3 implementation record](../implementation-plan.md#m33-implementation-record--complete)
links each acceptance case to passing tests: spoofed actor/installation/App,
tenant isolation, revoked authority and late results, exact manifest and
single-repository token subsets, secret-canary scans, pagination/additive fields,
permission/denial/rate/removal, clean/upgrade/catalog/RLS checks, generated API
and accessible browser paths. All required gates passed on 2026-10-26; optional
live-provider qualification was not run. This records technical choices within
the requested package and §33; it does not claim separate product-owner approval
or broaden product policy.
