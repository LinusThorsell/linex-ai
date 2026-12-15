# Project secret registry

Owners can create OCI registry credentials and agent-accessible environment
values on the organization Secrets page. The authenticated administrative
route requires the existing tenant access reason. Write requests carry a
one-time value through the trusted proxy over TLS. Public reads return display
names, types, version identifiers, lifecycle times, and scoped grants. The
organization list and version history are bounded and keyset-paginated.
Replacement, version revocation, and removal require the current revision.
Creation and grant approval use scoped idempotency records.

An Owner approves a secret for one project. An OCI grant identifies one
hostname and namespace prefix. Matching the prefix requires a complete
repository path component. Settings pin one version per OCI grant. An
environment grant approves stages independently,
with an empty selection as the default. Operators attach approved grants and
select exact versions in project settings. Settings history captures references,
environment names, and stage selections. Repository code and Codex can read
and exfiltrate environment values granted to their stages.

An execution pins the approved references from its settings revision in the
same transaction as the execution definition. Retry and revision retain their
selected settings. Restart follows the latest eligible settings selection.
Replacing a secret advances its head and preserves existing versions. Removing
a secret, revoking a version, or revoking a grant immediately changes admission.
The queue reconciliation worker records `secret_unavailable` for affected
queued tasks. Claim checks current authorization under the organization and
project locks even before that reconciliation runs. Stage admission also
locks the task and execution runtime, checks the current assignment and fence,
and checks the exact pinned scope. An exposed process may finish. Project
restore retains old settings and requires approvals under the new grant
generation.

On the Secrets page, choose **Check credential** for the current OCI version.
Enter the exact lowercase hostname and full repository path. Submitting the
check authorizes that target to receive the credential. Use a dedicated
read-only credential. A successful check confirms authenticated read access.
An anonymously readable repository yields an unverified result. A Platform
Administrator supplies a reason and the exact target previously approved by
an Owner for that version.

The observation includes the version, target, result and database timestamp.
Replacement, revocation, scope changes, and initiating authority changes
fence delayed results. A replacement needs its own explicit check. Admissions
and completed observations are audited as metadata. The provider probe sends
scoped GETs only.

Migration 28 adds the registry, version metadata, envelope inventory, project
grants, settings references, and execution pins. The migration backfills the
reference count and grant generation for older immutable settings. An old
settings revision with unresolved references remains blocked. Migrations 1–27
remain frozen. Deploy the migration before starting schema-28 Managers.
Rotation uses the M5.1 writer gate and exact-envelope compare-and-swap. Both
secret kinds share an inventory table whose immediate key-catalog foreign key
also qualifies independent retirement.

Migration 29 adds the version-scoped OCI check target and a narrowly scoped
envelope-read RLS policy. Migrations 1–28 remain frozen. Deploy the migration
before schema-29 Managers.
The exact target lookup used the composite primary-key index in a
runtime-role plan with 15,000 synthetic target rows.

## Brokered runtime import

The Supervisor requests one canonical image reference with an explicit tag or
SHA-256 digest. The execution's immutable grant and version pins constrain the
request. The worker route remains disabled pending M6.4, which must verify
both the current generation identity and the OCI-audience execution
capability. M6.3 owns Supervisor and rootless Docker deployment. M5.6 owns
environment materialization and redaction.

The downloader resolves the registry once and pins TLS connections to the
validated public addresses. Basic credentials and same-origin Bearer tokens
stay within the broker. Cross-origin token issuers, mirrors, storage redirects,
foreign layers and manifest-supplied URLs require trust the v1 grant cannot
express. Configure private registries to serve the image directly over HTTPS.

The broker verifies manifest and config SHA-256 identities, layer descriptor
sizes and digests, and decompressed layer identities. It unlinks a root-owned
authorization file before writing to it and verifies cleanup before loading
the local image archive. The Docker CLI runs at the agent UID. The daemon
receives image content through its Unix socket. A cleanup verification failure
requires worker disposal. A successful outcome includes the verified manifest
and Docker config identities. Runtime presence is point-in-time.

For approved tagged Compose images, broker each reference before starting
Compose with `pull_policy: never`. An explicit digest pull can use the
verified local image ID. Registry credentials stay outside Compose
configuration and the agent's Docker credential store.

## Verification

| Requirement                                                                                                     | Evidence                                                                                                                                                                                                    | Target                                                           |
| --------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Exact registry hostname and namespace component boundary, independent environment stages, and overlap rejection | `exact_registry_hostname_and_namespace_component_boundary`, `environment_grants_default_to_no_stages_and_allow_only_the_selected_stages`, and `environment_names_are_resolved_independently_for_each_stage` | `make test-unit`                                                 |
| Registry isolation, conditional writes, exact settings and execution pins, rotation, and claim and stage races  | `postgres_m5_4_contract`                                                                                                                                                                                    | `POSTGRES_TEST_SHARD=credentials make test-integration`          |
| Populated forward upgrade, frozen history, forced RLS, and catalog integrity                                    | `postgres_m5_4_upgrade_contract` and the schema startup contract                                                                                                                                            | `make lint`, `make test-integration`, `make compose-smoke`       |
| Write-only API, CSRF, trusted TLS, reasoned administration, identity, and supported HTTP aliases                | `secret_values_are_write_only_in_generated_operations`, `plane_connection_vertical_contract`                                                                                                                | `make test-unit`, `make test-integration`, `make generate-check` |
| Secret entry, keyboard operation, stage warnings, and delayed tenant responses                                  | `organization-secrets.spec.ts`, `project-settings.spec.ts`                                                                                                                                                  | `make test-e2e`                                                  |
