# ADR-0036 — Deployment credential key lifecycle

- Status: Implementation decision within the approved v1 specification
- Date: 2026-11-24
- Work package: M5.1
- Spec references: §§4.4–4.5, 5.3, 6.3, 15.1, 17, 20–21, 23–25
- Extends: ADR-0017, ADR-0018, ADR-0021, ADR-0028

## Envelope and inventory

Retain the existing ring AES-256-GCM envelope. Its 96-bit nonce is random and
fresh for every seal. AAD starts with the existing format marker and binds the
length-delimited tenant, logical resource, immutable record, credential type and
deployment key version. The existing credential value, ID, revision, references,
author and timestamps survive re-encryption. Only the physical envelope changes.
After the compare-and-swap commits, the displaced envelope is inaccessible from
live application rows. Backups, snapshots and historical recovery points can
still contain it.

| Family                        | Logical resource and record                                                      | Live retention and consumption                                                                                                                                                                                                                |
| ----------------------------- | -------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Plane API keys                | Connection and credential version                                                | Every retained version counts, including versions of removed connections. Connection checks, setup, workflow and ingestion may hold pins to these IDs.                                                                                        |
| Plane webhook secrets         | Project and webhook secret version                                               | A new secret advances the head and retains the old version. Setup and admitted deliveries retain their exact pins. Project lifecycle status does not change the inventory.                                                                    |
| GitHub authorization material | Installation connection and immutable material ID on the authorization operation | A pending operation carries material. Claim atomically clears all envelope fields before provider work. Expiry, invalidation and removal count as scrubbing only once the clearing transaction commits. The operation survives as provenance. |

GitHub installation access tokens and human OAuth tokens are never stored as
recoverable credentials. The other persisted hashes and callback locators are
outside this AEAD inventory. Later packages adding storage families must add
their own authenticated binding, write guard, scoped rotation and reference
indexes and extend the retirement/catalog checks before their first write.

The Plane repository creates and checks out API-key versions in
`connections.rs`. Project setup, ingestion eligibility and task refresh also
read pinned Plane credentials. Connection removal retains the key row.
`projects/setup/webhook.rs` advances the webhook head, while
`projects/setup/ingress.rs` reads the pinned version during callback verification.
`github_connections/authorization.rs` writes and resumes pending material and
clears it transactionally at claim. Reclamation and lifecycle invalidation in
`github_connections/checks.rs` and `github_connections/lifecycle.rs` clear
material when they transition the operation. PostgreSQL retains every old
envelope until the corresponding replacement or clearing transaction commits.

## Authorization and execution

Use a local Manager operational command authenticated with a normal GitHub
OAuth session. Read the opaque session proof on standard input. Keep the
platform numeric allowlist, current user state, and typed platform authority.
Lifecycle commands produce only safe progress and evidence metadata. Use
bounded operational reason codes and opaque evidence IDs. Add no network
route, separate login, migration credential requirement or plaintext
retrieval operation.

An accepted operation stores its actor, numeric identity, reason, correlation,
source and destination. A Manager replica claims a short PostgreSQL transaction
with an operation row lock and skips a lock held by another replica. This lock
is the fence. The transaction owns progress, tenant audit, envelope CAS and any
terminal observation together. There are no remote calls or detached writes.
A crash rolls back the whole batch and releases its lock. Recheck the initiating
actor's allowlist and active database identity before each batch. A revoked
operation is blocked with safe audit evidence. A current administrator may
reauthorize unfinished work under a new audited operation.

Each batch handles one explicit tenant, including suspended or logically
removed data. A dedicated maintenance RLS scope can read the three inventory
families for that tenant and update only their envelope columns. Restrictive
update policies keep the newly granted Plane and webhook envelope columns
immutable in ordinary contexts. GitHub's existing consumption and scrub
authority remains in its existing contexts. Audit under the matching
platform-organization scope in the same transaction.

Use small indexed keyset batches. Compare against the exact source envelope
and record identity at commit. A row consumed, removed or replaced concurrently
can win the CAS without resurrecting data. Authentication failure leaves the
source untouched and commits a safe blocked diagnostic. Progress can resume
after an authorized repair without skipping a remaining source row.

## Rollout and retirement

Deploy the schema and lifecycle-aware binaries before initiating cutover.
Stage both keys on every reader before admitting the destination as writer.
The deployment key label names immutable key material and is never reused.
Schema compatibility and the readiness inventory are checked independently.
Readiness sees labels only, including the admitted writer and still-required
source keys. A replica staged for read compatibility can remain ready during
the active-key configuration rollout. A write from a replica still configured
with the old active key fails before persisting an envelope.

Every normal credential write takes the shared transaction advisory guard
and validates its configured envelope version against the durable database
write gate. Activation and retirement take the exclusive guard. A cutover
waits for in-flight old writers and permanently prevents new old-key writes.
Newly created encrypted rows always reference the existing metadata catalog via
validated immediate foreign keys.

Completion requires a tenant-by-tenant indexed walk of the three families.
Retirement independently deletes the old metadata catalog row under the
exclusive guard. The validated immediate foreign keys examine the physical
live references across all tenants and storage families, including rows hidden
from ordinary RLS. A remaining reference or an inconclusive verification aborts
the transaction. A durable write gate prevents reuse while the retirement
record preserves the proof. Keep source labeling and recovery material until
both the live and backup proofs commit. Database verification timestamps use
PostgreSQL time.

Retirement records the independently checked live result and an authorized
operator's attestation referencing backup inventory evidence maintained
outside Manager. The attestation must cover recovery points through at least
the database-observed zero-live-reference watermark. An aged-out attestation
requires at least the specified 30-day retention period after that watermark
and verification of actual expiry across all retained database backups,
snapshots and PITR timelines. Alternatively, record evidence of separately
controlled recovery material demonstrably usable with those backups. Backup
scheduling and custody remain outside this work package.

Task cursor signing continues to derive distinct HMAC keys from the same
mounted keyring. A staged old signer and a new signer both verify both keys.
After key removal, cursors signed by the removed key fail validation and callers
restart pagination from the first page. No cursor is an authorization grant.

## Alternatives and verification

Copying credential versions or leaving superseded envelopes in a live history
table would change pins or keep the source key live. Readiness labels alone
cannot prove retirement. A database routine or trigger would violate ADR-0016.
An application mutex cannot protect writes across replicas. A public API would
add an unnecessary contract and exposure surface.

Verify the pinned envelope and AAD, all physical reference families, immutable
pins, concurrent write admission and batch CAS, transaction rollback and
takeover, authorization and metadata-only audits, independent catalog and
backup proof, cursor rollout, clean and populated upgrades, and real readiness.
Migration 24 is forward-only. Migrations 1–23 remain frozen.
