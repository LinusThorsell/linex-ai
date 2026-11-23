# Project setup and readiness

M3.6 uses the existing organization connections, project mappings and immutable
settings. [ADR-0021](../adr/0021-project-setup-readiness-and-webhook-verification.md)
records the setup architecture and owner-approved webhook boundary. The
[acceptance map](m3-6-plan.md) and
[completion record](../implementation-plan.md#m36-implementation-record--complete)
track the passing qualification gates and later-package boundaries.

## Continue setup

The organization page presents the seven steps in spec §8.1. It confirms the
current organization/Owner, reads saved GitHub and Plane connections and links to
their existing editors. Codex credential verification and authoritative Hetzner
selection remain unavailable. Retention is reviewed and saved in the existing
project settings editor; the v1 default is 30 days with 1–90-day overrides.
Creating a project does not remove any scheduling blocker.

Open **Setup and readiness** from a project's configuration page. Owners and
assigned Operators can use this page. Operators cannot manage or retrieve the
organization's Plane API key or GitHub authorization material. Platform
administration uses the separate administrative project route and requires a
reason for each protected read, poll and change. Viewer projections contain no
setup configuration, callback locator or secret metadata.

1. Save existing Plane/GitHub mappings and a settings revision. State IDs may be
   empty for the initial provider discovery.
2. Run provider verification. Linex reads complete bounded Plane label/state
   catalogs and attempts each missing configured trigger/fixed label. It then
   reads labels independently; a create response never establishes readiness.
3. If Plane denies creation, create the exact listed names manually in the
   selected project's Labels settings. Resolve ambiguous names, choose the
   discovered Started/Completed state IDs in project settings, save, and verify
   again. Display names are not identities.
4. Review GitHub's independently observed target branch, exact commit, required
   installation grant and active rulesets. Workflow permission is required only
   when workflow-file edits are allowed. A known required-signature rule blocks
   readiness. Classic branch-protection signature policy stays explicitly
   unknown under the approved App grant; execution must check compatibility.
5. Configure and verify the webhook as described below. Refresh recovers saved
   configuration and the latest durable operation; pending/expired attempts can
   resume on another replica through an authorized poll. **Recover or continue
   verification** requests server-authorized recovery when a prior actor can no
   longer continue; current leases and retry deadlines are still respected.

## Manual Plane webhook

Provider verification or first secret submission allocates a random 256-bit
project callback locator. Copy the authorized callback URL into the selected
Plane workspace's Webhooks settings. Select work item/comment events using v2
`workitem.*` or legacy `issue`/`issue_comment` families. Plane webhook creation is
manual; Linex calls no invented webhook creation or test API.

Submit Plane's one-time signing secret. The existing AEAD/keyring encrypts it
with organization/project/credential-type/version binding. Secret replacement
advances the project aggregate revision and invalidates older verification.
Only version/time/delivery metadata can be returned afterward. The input clears
before CSRF acquisition or network dispatch and is never stored in browser
storage. After a conflict, deliberately refresh and re-enter the secret.

Create or update a synthetic work item in the selected Plane project and
refresh setup status. A matching, signed delivery updates the current
secret generation's **authenticated delivery observed** timestamp. An
unconfirmed delete or comment can be retained for later processing, but
does not qualify project setup.

With private object storage and durable ingestion configured, HTTP 200 means
the delivery survived both storage commits. Task eligibility is evaluated
asynchronously against the current Plane work item and project readiness.
Without durable ingestion, the callback records only the setup observation
and returns HTTP 503. In that deployment, disable the webhook after testing
to avoid Plane retrying and eventually disabling it.

Set **Plane automation account ID** on the project's settings revision only
when that exact Plane user UUID represents your automation account. A work
item assigned to anyone else is ineligible. The trigger label itself is a
scheduling request and does not depend on a linked Linex user account.

See [Plane delivery ingestion](plane-delivery-ingestion.md) for the storage
and processing guarantees.

## Durable observations and limits

M3.6 introduced migration **14**, `00000000000014_project_setup_readiness.sql`.
Migrations **1–13 remain unchanged**. Schema-14 Managers require
the explicit migration workflow before startup; rollback uses a compatible
binary, a forward correction or a verified restore. The completed migration baseline through 14 is frozen; further SQL corrections
require migration 15 or later. There are no new routines,
business triggers or RLS helpers.

Setup operations pin the aggregate/settings head, Plane connection/credential
versions, GitHub connection/repository observation and webhook secret version.
Current role, active organization, versions, operation fence and database-time
lease are rechecked before every provider request and result acceptance. No
transaction spans provider I/O. Observations expire after five minutes; negative
or newer attempts supersede older success. Later configuration cannot inherit
an earlier observation.

Plane traversal is capped at 20 pages of 100 records per catalog. Each request
uses the existing shared database budget. Same-resource projects share a durable
lease and per-label effect coordination. Persisted uncertain/reported-only
creates reconcile by independent listing and are not blindly sent again. A label
independently observed and later deleted can be recreated. Attempts use a
90-second fenced lease, a 75-second HTTP driver bound and at most four transient
attempts. Exact idempotency replacement occurs under its key lock independently
of expired backlog cleanup.

GitHub setup mints a Metadata/Contents-read token for exactly one selected
repository, retains it only in adapter memory and reuses the installation's
database budget. It never requests Administration or write permissions for setup.
Ruleset traversal is bounded to 1,000 rules and fixed provider origins. The public
callback shares the existing durable 600-per-10-minute per-IP webhook budget
with GitHub (the persisted legacy bucket name remains `github_webhook`). Admission
precedes body reads and signature work.

The readiness composer clears current, independently verified provider
prerequisites and reports ingestion availability from Manager configuration.
Codex health, authoritative machine selection, and secret verification remain
blocked until their validators are implemented.

## API and verification

Ordinary routes share the project Configure capability:

- `GET .../projects/{project_id}/setup`
- `POST .../projects/{project_id}/setup/operations` with strong aggregate
  `If-Match`, an idempotency key and an empty JSON object
- `GET .../projects/{project_id}/setup/operations/{operation_id}`
- `PUT .../projects/{project_id}/setup/webhook` with `If-Match` and a write-only
  bounded `secret`

The same handlers have separate `/api/v1/admin/organizations/...` ports requiring
`X-Linex-Admin-Reason`. Browser mutations require CSRF. The independent public
`POST /webhooks/plane/{locator}` requires bounded raw bytes and unambiguous Plane
delivery, event, and signature headers. Durable acceptance returns an empty
HTTP 200 response.
Malformed extractors and unavailable/unauthorized resources use stable safe API
errors. Callback URLs and secret/provider material never enter logs or audits.

Application policy/mapping matrices and reusable fake/TLS contracts run through
`make test-unit`. `postgres_m3_6_contract` and the real-session setup vertical run
through `make test-integration`, including isolation, concurrent replacement,
restart/fencing, unknown effects, revocation, immutable grants and rollback.
`project-setup.spec.ts` covers roles, manual fallback, conflicts, keyboard/axe,
mobile and delayed reads/mutations/CSRF/polls across route and tenant changes.
No live-provider test, task orchestration or general queue is part of setup.
