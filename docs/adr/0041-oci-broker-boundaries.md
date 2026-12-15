# ADR-0041 — OCI registry checks and isolated image import

- Status: Implementation decision within the approved v1 specification
- Work package: M5.5
- Spec references: §§4.4–4.5, 5.1, 6.5, 14.4, 15.2, 18, 24–25
- Extends: ADR-0002 and ADR-0040

## Decision

An Owner or reasoned Platform Administrator explicitly submits one canonical
registry hostname and repository for the current secret version. The check is
a bounded interactive read, like the existing Codex credential test. It probes
the repository's tag listing with a one-result bound. Anonymous access is
inconclusive. A result qualifies only after an authenticated read succeeds.
The check measures pull access and cannot establish the absence of write
access. Recommend dedicated read-only registry credentials.

An Owner explicitly approves the target by checking it. Administrators can
check an existing Owner-approved target with a reason. They cannot choose or
replace a destination for an unreadable stored credential. The target is
version-scoped and changing the scope advances its generation.

Open the envelope only in a check-specific RLS context for the authorized
tenant, secret and current version. Record the admission before contacting the
registry. Reauthorize the actor and check the same head, revision and active
version under the same organization lock before returning and auditing the
observation. Do not retain provider diagnostics or create a credential download.
Migration 29 adds Owner-scoped target approvals and the check-specific SELECT
policy and keeps migrations 1–28 frozen. The audited observation is scoped to
the exact version and repository.

The Supervisor contract consumes one canonical reference with an explicit
tag or SHA-256 digest and one pinned grant ID. Future Manager transport must
authenticate both ADR-0002 proofs for the OCI audience and use
`ExecutionSecretRepository::admit_secret_use` with that authoritative
assignment. The worker route remains disabled in M5.5. M6.4 owns the
authoritative proof exchange and revocation. M6.3 owns runtime provisioning.

The trusted downloader is the only registry HTTP client. For each operation
it resolves the single authorized hostname once, rejects mixed or nonpublic
answers, and configures a TLS client to dial only those validated addresses.
It uses the original hostname for certificate verification. Proxies and
automatic redirects are disabled. Basic and repository-specific pull-only
Bearer challenges are supported at the exact HTTPS origin. All manifest and
blob requests use generated paths within the same repository. Cross-origin
token issuers, storage/CDN redirects, foreign layers and manifest-supplied URLs
need trust that v1 grants cannot express and fail closed.

The Supervisor creates ephemeral root-only Docker-format authorization for
the native downloader. The rootless runtime receives verified image content
through a local, credential-free load. The adapter verifies the daemon reports
rootless operation before importing. The Docker CLI and daemon do not
perform the registry pull, and no authorization is passed to the Docker CLI
or daemon. Image identity derives from the verified manifest and config, and
the import is checked against that config identity. Availability in a runtime
under agent control is point-in-time. Compose can pre-pull individual approved
references through the same broker before local startup.

## Alternatives and verification

Passing Docker config to an agent-owned daemon exposes authorization in
the engine API. Prechecking DNS and handing the host back to a general-purpose
pull client creates a second resolution and redirect boundary. Proxying a
full registry or accepting provider-selected origins needs a broader v1 grant.

Verify the connector with isolated TLS registry contracts, test stale actor
and version results under independent PostgreSQL pools, and verify a local
rootless load, cleanup, and canary absence at the agent boundary.
