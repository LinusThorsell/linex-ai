# ADR-0017: Plane connections and the application encryption prerequisite

- Status: Implementation decision within the approved v1 specification
- Date: 2026-10-23
- Spec references: §§4, 5.3, 6.3, 6.6–6.7, 9.1, 15.1, 17–18, 24–25, 33
- Work packages: M3.2; encryption foundation consumed by M5.1

## Context

M3.2 needs recoverable encrypted Plane API keys before the administrative key
lifecycle package M5.1. Plaintext persistence or a temporary encryption scheme
would violate §15.1. Plane's documented v1 API requires a workspace slug for
project discovery; no workspace-enumeration endpoint is assumed.

## Decision

Use AES-256-GCM through the already locked `ring` implementation. Keys are
exactly 32 binary bytes loaded through the existing mounted active/previous key
configuration. Each immutable credential version has a fresh random 96-bit
nonce. Length-delimited authenticated associated data binds format, organization,
logical connection, immutable credential record, credential type, and deployment
key version. Ciphertext/nonce/key metadata have no public DTO. Plaintext uses
zeroizing, redacted storage. Startup and fresh readiness verify all referenced
versions against the mounted keyring, including retained removed connections.
M5.1 retains resumable administrative CAS rotation, retirement, and backup-age
verification; it must reuse this envelope rather than introduce another cipher.

`credential_key_references` is deployment metadata containing only distinct key
version labels. Credential rows reference it declaratively, allowing unscoped
readiness to inspect required versions without reading tenant ciphertext or
introducing an RLS helper. Runtime may insert/select labels and cannot delete
them. The check is deliberately conservative: labels remain required after
connection removal. M5.1 retirement may remove a label only after its independent
live-reference and backup-age proof. Tenant credential, operation, discovery,
observation, limiter, and idempotency rows all retain forced RLS.

Add forward migration 9; never rewrite migrations 1–8. Connection deletion is a
revision-checked logical removal. Immutable keys and observations remain for
history, while new use and readiness stop immediately. Later project mappings
must reference the tenant/connection tuple and recheck active state, rather than
copying credentials or deleting referenced history.

Use application-owned typed discovery/health and limiter ports. The Plane crate
owns fixed-origin HTTP, `X-API-Key`, `/work-items/` payload normalization, bounded
pagination, no redirects, and no ambient proxy. Workspace selection is explicit
and validated, and project discovery reports completeness for that workspace
only. It never claims to enumerate all workspaces or validate project setup.

Connection operations are narrowly scoped durable records, not the Milestone 4
job/outbox system. Requests return an operation immediately. Polling can resume
an expired lease on any replica. Each lease/fence pins connection revision and
credential version; each provider request rechecks current authority and active
connection before decrypting. Completion checks fence, revision, and version in
one transaction. Removed connections and revoked actors cannot publish results.
Operation attempts and provider work have finite page/request/response/time
bounds. HTTP calls run outside database transactions.

Every Plane request reserves shared budget atomically under a PostgreSQL row
lock. Application policy uses database-observed UTC, honors provider reset and
retry observations conservatively, and preserves a configurable critical reserve.
Stale responses may lower budget or extend throttling; they cannot reopen it.
The adapter supplies the current 60/minute default, outside domain policy.

Owner routes live under `/api/v1/organizations/{organization_id}/connections/plane`.
Separate admin routes require current numeric administrator authority, reason,
and audit. Create uses `Idempotency-Key`; removal and operation requests use
`If-Match`. Explicit DTOs expose only safe metadata and version-bound observations.
The project-health seam requires the existing project health capability and a
future authoritative project-to-connection resolver. M3.2 adds no Operator
organization permission and does not fabricate a mapping.

## Alternatives and consequences

Synchronous multi-page browser requests would couple completion to one request
and replica. Process-local limits would oversubscribe a shared API key. Generic
jobs, setup, labels, webhooks, or rotation administration would cross package
boundaries. Those alternatives are excluded. Poll-driven recovery requires an
authorized consumer to continue polling; it does not promise unattended recurring
health checks. M3.4/M3.6 and Milestone 4 remain responsible for their consumers.

## Verification and approval status

Required evidence is the M3.2 acceptance matrix: encryption tamper/AAD/key tests,
actual-adapter adversarial HTTP contracts, runtime-role RLS and separate-pool
limiter races, removal/revocation/late-fence tests, generated API and Owner browser
flows, delayed tenant-switch tests, keyboard/axe, and the repository handoff gates.
This records implementation choices permitted by §33 and the implementation
request. It does not claim separate product-owner approval or alter product policy.
