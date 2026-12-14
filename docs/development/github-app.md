# GitHub App connections

The App uses a separate consent flow to connect selected repositories to a
Linex organization. M3.3 is complete; the
[implementation record](../implementation-plan.md#m33-implementation-record--complete)
tracks its acceptance evidence and passing checks.

## Registration contract

Use the public App described by
[`github-app-manifest.json`](github-app-manifest.json), independently of the
human OAuth App. Replace the example HTTPS origin with the actual deployment
origin when registering. `callback_urls` configures user authorization;
`setup_url` opens the existing organization chooser and confers no ownership.
Choose a Linex organization, open its GitHub connections, and select **Find
installations with GitHub**. Authorize the App on GitHub and choose the account's
installation in Linex. Linex verifies access again before storing the connection.
The installation must grant selected-repository access, and your GitHub account
must be able to administer at least one of those repositories.
The webhook URL is the Manager's `/api/v1/webhooks/github` route. The JSON
contains no registration-handshake `redirect_url`: this package does not host
App registration or consume a manifest-conversion credential response.

The explicit subscriptions are `push`, `pull_request`, `pull_request_review`,
`pull_request_review_comment`, `issue_comment`, `check_run`, `check_suite`,
`status`, and `workflow_run`. GitHub automatically delivers `installation` and
`installation_repositories`; they cannot be manually selected and therefore
are absent from `default_events`. GitHub also automatically delivers
`github_app_authorization`; M3.3 stores no user token and does not continue
calling on behalf of a revoked user.

The exact repository permissions are Metadata read, Contents write, Pull
requests write, Issues write, Checks read, Commit statuses read, Actions read,
and Workflows write. No organization or account permissions are requested.
The registration grant supports the specified v1 collaboration endpoints;
M3.3 does not implement those effects. The application checks the baseline
grant separately from a metadata-only health call. Workflows is required only
when a later project explicitly allows workflow edits.

## Credentials and protocol

`LINEX_GITHUB_APP_ID`, `LINEX_GITHUB_APP_CLIENT_ID`, one of
`LINEX_GITHUB_APP_CLIENT_SECRET` / `_FILE`,
`LINEX_GITHUB_APP_PRIVATE_KEY_FILE`, and one of
`LINEX_GITHUB_APP_WEBHOOK_SECRET` / `_FILE` form a complete independent family.
Prefer mounted secret files. `LINEX_GITHUB_API_VERSION` must be `2026-03-10`;
App-only configuration rejects other versions too. OAuth-only deployments
continue to require no App credentials. The App adapter has no production
endpoint override or fake selector.

The separate App authorization flow uses PKCE S256 and random state, with no
OAuth scope request. After exchanging the code, the adapter verifies the
current numeric user identity through `/user` and the requested installation
through the complete paginated `/user/installations` response. It rejects a
different App, suspended installation, or `repository_selection=all`. It
discovers accessible selected repositories through
`/user/installations/{installation_id}/repositories`. Application policy permits
delegation only for repositories where that actor has administration authority;
a read-only collaborator cannot delegate the App's write grant. Display names
and browser-supplied installation IDs never establish authority.

The adapter keeps App user tokens and returned refresh tokens in zeroizing
memory and never exports them. Each outbound request requires fresh application
authorization and a shared-budget reservation; returned data is checked against
current authority again after the response body is read. Resource inspection
admission includes the exact repository ID so an installation routing ID alone
cannot authorize guessed repositories.

Health signs an RS256 App JWT (60-second clock allowance; ten-minute total
issued-at/expiry span), queries `/app/installations/{installation_id}`, and
requests an installation token with exactly:

```json
{
  "repository_ids": [456],
  "permissions": { "metadata": "read" }
}
```

It verifies the token response's exact repository selection, permission subset,
and expiry of at most one hour, then lists `/installation/repositories` using
that one-repository token and verifies the returned numeric repository/account
identity. Tokens with excess permissions, multiple repositories, different
IDs, expired or excessive lifetimes fail before repository use. Token formats
are bounded strings, including GitHub's newer stateless format; no fixed
40-character token assumption exists. No installation token enters a database,
public DTO, worker, child process, filesystem, log or diagnostic source chain.

HTTP requests use fixed HTTPS origins, explicit REST-version headers, no
redirects or ambient proxy, ten-second request and thirty-second operation
deadlines, 1 MiB response bounds, 100-row pages and at most 1,000 discovery rows.
Exceeding bounds fails the operation instead of publishing a partial snapshot.
Pagination constructs the next fixed-origin page locally and never follows
provider `Link` URLs. Duplicate IDs and changing counts fail closed. Missing
resources, permission denial, primary/secondary limits and transient errors
remain distinct safe outcomes. Secondary limits without retry headers receive
the existing conservative shared-throttle policy.

## Lifecycle boundary

The lifecycle verifier checks the exact raw-body HMAC with constant-time
verification before JSON parsing, bounds content and identifiers, and verifies
the configured App, installation and account identities. It accepts only
installation/repository-selection event families. Its normalized observations
can invalidate a connection or exact removed repositories; creation,
unsuspension and new permissions cannot establish ownership or restore
readiness. Application and deduplication commit transactionally under an explicit
verified tenant scope before acknowledgment. General collaboration ingestion,
task routing and recurring reconciliation remain M8.1.

## Verification

The actual adapter's TLS fixture lives only in
`crates/provider-github/tests/support/app_protocol.rs`, included under `cfg(test)`.
It resolves the fixed GitHub hosts to a local TLS server, validates request
headers/forms/token scope, and independently verifies JWT signatures. It has no
production export, selector or arbitrary-endpoint constructor. Unit policy
tests live in `crates/application/src/git_connections.rs`; lifecycle signature
tests live beside the verifier.

Forward migration 10 persists connection metadata, encrypted browser protocol
material, fenced operations, immutable observations and lifecycle deduplication.
It changes no frozen migration 1–9 and adds no database routine or business
trigger. A verified lifecycle event first reads only its installation locators,
then enters a separate explicit tenant scope. That scope can invalidate even a
suspended organization but cannot mutate the organization, associate an
installation or restore readiness. Repository removals cancel in-flight
authorization and affected health attempts before acknowledgment.

`/api/v1/webhooks/github` is available with App configuration independently of
human OAuth. Forward migration 11 admits at most 600 requests per trusted
client IP per fixed ten-minute window through the shared PostgreSQL ingress
buckets. Admission precedes body reads, hashing, signature verification and
replay routing, including unsigned requests. Exhaustion returns the stable
`429 rate_limited` envelope and `Retry-After`; persistence failure returns `503`.
It verifies raw signed bytes before routing and rejects duplicate
protocol headers. Registered events outside this package are authenticated and
acknowledged without starting collaboration work. No raw webhook body, provider
token or authorization code is persisted.

## Connection workflow

Owner routes live under
`/api/v1/organizations/{organization_id}/connections/github`; corresponding
`/api/v1/admin/organizations/{organization_id}/connections/github` routes require
fresh platform administration and `X-Linex-Admin-Reason` on every request. List,
read and logical removal remain available when App authorization is unconfigured.
The list reports `authorization_available` and `discovery_available` so clients
can show the relevant actions.

POST to `/discoveries` with CSRF and an idempotency key before asking users to
choose an installation. The existing App callback returns to Linex with a
discovery ID. GET `/discoveries/{discovery_id}` for the initiating actor's
short-lived catalog. Forward migration 27 stores the attempt and catalog in
PostgreSQL and includes pending browser proofs in credential-key rotation.

POST the selected installation ID (an exact decimal string) and display name with CSRF
and an idempotency key to start App consent. The returned authorization URL and
HttpOnly protocol cookie resume the same pending attempt on an exact retry.
The callback at `/api/v1/connections/github/callback` consumes the browser proof,
independently verifies the initiating actor's immutable GitHub ID and selected
installation, and redirects to a clean UI completion URL. It does not replace
the human session or trust a setup URL's installation ID.

Successful discovery appends a complete selection observation and advances the
connection revision. GET `/{connection_id}/repositories` returns revision-bound
keyset pages with exact string IDs, including values above JavaScript's safe
integer range. POST `/{connection_id}/checks` with `repository_id`, `If-Match`,
CSRF and an idempotency key starts a durable metadata health check. Poll
`/{connection_id}/operations/{operation_id}` for permission, denial, rate,
archived, disabled or permission results. A successful metadata-only check
completes the operation and leaves readiness `unchecked` in the repository
catalog. Project setup verifies the configured branch separately.
GitHub can return `default_branch: "main"` for a repository with no commits.
Neither that name nor repository size proves a branch/commit exists. Only an
explicit initialization observation can establish `ready` or `empty`; M3.3
keeps its Metadata-read token subset. Repeated consent at
`/{connection_id}/authorizations` refreshes ownership/selection. DELETE requires
`If-Match` and preserves history. Every provider request and final write
rechecks current scoped authority and its durable lease.

```sh
nix-shell --run 'cargo test -p linex-provider-github --lib --locked'
nix-shell --run 'cargo test -p linex-application --lib --locked'
nix-shell --run 'cargo test -p linex-manager --test config_contract --locked'
nix-shell --run 'cargo test -p linex-manager --test github_lifecycle_http --locked'
nix-shell --run 'make test-integration'
```

The six-entry PostgreSQL suite includes `postgres_m3_3_contract` and upgrades from
every exact migration prefix through 9. It covers the real application and
runtime-role persistence boundary, with behavioral provider controls confined to
test support. `git_connection_vertical_contract` adds the real
session/RBAC/encryption/SQL HTTP path, idempotent consent replay, cookie and audit
reason tampering, exact numeric IDs, cursor revision conflicts, health and
removal. The harness scans every persisted row in plaintext and bytea encoding
for its synthetic authorization code canary. `postgres_m3_3_contract` also checks
the real runtime-role keyset plan over 1,000 verified selected repositories.

The actual TLS-backed App adapter and M3.1 Git suite share the applicable
repository-read contract in `tests/contract/providers/git_read.rs`. Pagination
remains tested at each port's real boundary; no M8 method or synthetic paginator
is introduced to satisfy that read subset. No live-provider qualification is
claimed. All required acceptance gates, the full isolated browser suite and all
eight changed-component Svelte autofixers passed; the implementation record lists
the exact verification targets.

## Official protocol references

Reviewed on 2026-10-26:

- [Manifest parameters](https://docs.github.com/en/apps/sharing-github-apps/registering-a-github-app-from-a-manifest)
- [Setup URL spoofing warning](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/about-the-setup-url)
- [App user tokens and PKCE](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app)
- [Installation and user-access discovery](https://docs.github.com/en/rest/apps/installations)
- [Installation-token scope and lifetime](https://docs.github.com/en/rest/apps/apps?apiVersion=2026-03-10)
- [Automatic installation events](https://docs.github.com/en/webhooks/webhook-events-and-payloads)

## M3.6 setup extension

[Project setup and readiness](project-setup.md) documents the new project-scoped verification flow, migration 14, current-observation and authorization fences, later readiness blockers and owner-approved webhook 503 boundary. Existing connection/settings history and authority boundaries remain binding. The [acceptance map](m3-6-plan.md) tracks the new contract, runtime-role, HTTP and browser checks; it does not claim later ingestion or execution is implemented.
