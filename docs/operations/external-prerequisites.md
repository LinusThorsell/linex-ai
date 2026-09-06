# External implementation and release prerequisites

This checklist tracks external decisions and resources that cannot be committed to the repository. It is not a secret inventory and must never contain access tokens, client secrets, private keys, authentication bundles, database URLs, raw account identifiers that are treated as sensitive, or production/customer data.

Fake-backed implementation is intentionally not blocked by these resources. A package may use deterministic fakes until its named live qualification gate, but no live-dependent package or release gate is complete without its required resource and evidence.

## Ownership and status

- Initial product and operations owner: Linus Thorsell.
- Allowed status values: `not-needed-yet`, `requested`, `ready`, `blocked`, `expired`, `destroyed`.
- Record safe resource aliases here. Store real values only in the approved deployment configuration or secret facility.
- Every live test resource must have an owner, purpose, environment, least-privilege scope, rotation/destruction plan, and last verification date.
- Never use customer tenants, customer repositories, or production data for acceptance testing.

## Version decisions

Versions are implementation artifacts, not timeless product policy. Resolve them at the owning package, pin them in machine-readable files, and update them only through review and the required ADR/changelog process.

| Item                                                  | Required by    | Authoritative record                                                                       | Readiness rule                                                                                                                             |
| ----------------------------------------------------- | -------------- | ------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Rust toolchain and Edition 2024-compatible components | M1.1           | `rust-toolchain.toml`, `Cargo.lock`, `tooling/pins.json`                                   | Exact supported stable version; clean metadata and checks pass                                                                             |
| Node.js and pnpm                                      | M1.1           | `.node-version`, `shell.nix`, Corepack metadata, `tooling/pins.json`, and `pnpm-lock.yaml` | Exact versions; frozen install and UI checks pass                                                                                          |
| PostgreSQL integration image                          | M1.4           | `tooling/pins.json`, ADR-0006                                                              | PostgreSQL 18.6 image is digest-pinned; SQLx/RLS/TLS contract passes                                                                       |
| Local PostgreSQL and S3-compatible Compose images     | M1.5           | `tooling/pins.json`, Compose, ADR-0006/0007                                                | PostgreSQL 18.6 and VersityGW 1.7.0 are tag-and-digest pinned; Versity is local/CI only after the archived MinIO security gate             |
| Local development/proxy/fake images and tools         | M1.5           | `tooling/pins.json`, Compose/Dockerfiles, `shell.nix`                                      | Rust/Node/WireMock/Traefik, Watchexec, Actionlint, and Docker Compose have immutable identity, source, license, purpose, and policy checks |
| GitHub Actions                                        | M1.5           | `tooling/pins.json`, `.github/workflows/ci.yml`                                            | Every action uses a reviewed full commit SHA; read-only fork-safe workflow policy passes                                                   |
| Base OS and worker build dependencies                 | M6.3           | worker-image sources/lock data and provenance                                              | Reproducible build from reviewed source with immutable output identity                                                                     |
| Worker protocol and Supervisor version                | M6.3–M6.4      | shared protocol crate and image manifest                                                   | Manager rejects incompatible versions before commands                                                                                      |
| Codex CLI                                             | M6.3/M7.4      | platform setting plus worker image/runtime manifest                                        | Exact version and integrity source recorded; locally tested by the Platform Administrator                                                  |
| GitHub REST API version                               | M2.1           | `LINEX_GITHUB_API_VERSION`, OAuth adapter contracts, `docs/development/github-oauth.md`    | Exact supported `2026-03-10` header; official behavior rechecked 2026-09-06                                                                |
| GitHub App manifest                                   | M3.3/M8.1      | future App adapter configuration, contract fixtures, ADR/changelog                         | Exact repository permissions/events contract-tested separately from OAuth                                                                  |
| Plane API/webhook contract version observations       | M3.2/M4.2      | adapter contract fixtures and changelog                                                    | Current `/work-items/` and webhook behavior verified without leaking payloads                                                              |
| Application/container dependencies                    | Owning package | lockfiles and image digests                                                                | Frozen/reproducible resolution plus vulnerability/license review                                                                           |

M1.1 resolves Rust 1.98.1, Node.js 24.20.0 LTS, pnpm 11.25.0, an immutable Nixpkgs revision, exact UI dependencies, and Gitleaks 8.30.1 by OCI digest. M1.5 adds Docker Compose 5.4.0, Actionlint 1.7.12, Watchexec 2.5.1, digest-pinned development/service images, and commit-pinned GitHub Actions. `docs/development/version-policy.md` records primary sources, licenses, the MinIO/Versity security decision, residual risk, and the reviewed update procedure. These are repository-local development inputs and contain no provider or production identifiers.

## Non-production live-provider resources

Actual secret locations should be referenced only by a safe secret-store/configuration alias. Rotate or destroy test credentials after acceptance and whenever exposure is suspected.

| Resource                            | Minimum isolation and scope                                                                                               | Needed for                                            | Status         | Safe alias / owner / last verified                                 |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- | -------------- | ------------------------------------------------------------------ |
| GitHub OAuth application            | Dedicated development/acceptance callback URLs with wildcard matching disabled; identity scopes only; no repository scope | Optional post-M2.1 manual live check; M10.6 mandatory | not-needed-yet | Owner: Linus Thorsell; setup in `docs/development/github-oauth.md` |
| GitHub App and installation         | Dedicated test organization/repository; selected-repository installation; exact least permissions and webhook events      | Optional M3.3/M8 live contracts; M10.6 mandatory      | not-needed-yet | Owner: Linus Thorsell                                              |
| Plane Cloud workspace/project       | Dedicated test workspace/project, automation identity if used, labels/states, webhook, least-privilege API key            | Optional M3.2/M4.2/M8.7 checks; M10.6 mandatory       | not-needed-yet | Owner: Linus Thorsell                                              |
| ChatGPT/Codex test account          | Dedicated acceptance identity where practical; no unrelated conversation or organization data                             | Optional M5.2/M7.4 check; M10.6 mandatory             | not-needed-yet | Owner: Linus Thorsell                                              |
| OpenAI API test project/key         | Dedicated project with bounded spend and no unrelated access; used to test the alternative credential type                | Optional M5.2/M7.4 check; release support evidence    | not-needed-yet | Owner: Linus Thorsell                                              |
| Hetzner Cloud test project          | Dedicated project/token with only required cloud permissions and explicit capacity/cost monitoring                        | Optional M6 live checks; M10.6 mandatory              | not-needed-yet | Owner: Linus Thorsell                                              |
| PostgreSQL qualification database   | Non-production cluster/database with separate migration/runtime roles and no production data                              | M9.6b/M10.3/M10.5                                     | not-needed-yet | Owner: Linus Thorsell                                              |
| S3-compatible qualification storage | Private non-production bucket/prefix and least-privilege credentials; no public access                                    | Optional object adapter live check; M9.6c/M10.6       | not-needed-yet | Owner: Linus Thorsell                                              |
| Public test domain and TLS          | Separate OAuth/webhook/worker endpoints with valid TLS and reviewed trusted-proxy configuration                           | Live webhook/worker qualification; M10.6              | not-needed-yet | Owner: Linus Thorsell                                              |

## Hetzner qualification inventory

Complete this section before creating the first live worker. Values belong in deployment configuration or its secret store; this document records only safe aliases and evidence.

- [ ] Dedicated Hetzner project and least-privilege API-token alias exist.
- [ ] Default architecture, location, and server-type allowlist are recorded and availability is queried live.
- [ ] Network and firewall aliases/IDs are configured; rules deny inbound SSH/application traffic and cover the intended IPv4/IPv6 policy.
- [ ] Primary IPv4 creation/auto-delete behavior is verified and orphan cleanup has a test resource.
- [ ] Golden/official base image source is pinned.
- [ ] Linex worker image has an immutable provider image ID, build-source revision, provenance, and self-check evidence.
- [ ] Cloud-init template version and Manager public endpoint are configured without tenant/provider credentials.
- [ ] Account quota and expected test cost are reviewed before running destructive/rebuild/billing-boundary scenarios.
- [ ] Dedicated test servers, images, volumes, and IPv4s have a post-test destruction/reconciliation checklist.

## Backup and recovery ownership

Backup configuration is not complete merely because a scheduled command exits successfully. A successful isolated restore is the evidence that a backup is usable.

- Initial accountable owner: Linus Thorsell.
- PostgreSQL backup target: choose before M9.6c; encrypted, six-hour schedule, 30-day retention.
- Object backup/replication target: choose before M9.6c; encrypted, daily schedule, 30-day retention.
- Prefer a separate account, project, or failure domain from the primary database/object storage where practical.
- Keep encryption-key recovery material under separate access/control from backup data. Record only its safe custody alias here.
- Restrict backup writers from deleting or rewriting prior recovery points where the selected service supports it.
- Restrict restore credentials and do not make a restored environment publicly reachable until isolation checks pass.
- Quarterly rehearsal must measure the six-hour RPO and four-hour RTO targets and verify migrations, RLS/tenant isolation, ciphertext/key mapping, artifact integrity, retention metadata, and absence of worker snapshots.
- Failures, missed schedules, retention drift, or missing key material require a visible operational finding and block M10.5 until resolved.

## Legal and release review

- [ ] Commit the official unmodified PolyForm Shield 1.0.0 license text and Linus Thorsell copyright notice in M1.1.
- [ ] Produce dependency licenses/notices and an SBOM during release preparation.
- [ ] Obtain qualified legal review before a public or commercial launch, including confirmation that the intended hosted-service use and restriction on reselling the software itself are represented correctly.
- [ ] Record counsel/date/outcome in private operational records. This repository should contain only a safe approval status and any approved public notices.
- [ ] Do not represent automated license scans as legal advice.

The M1.1 worktree contains checksum-verified official license text and the required notice. The first item remains unchecked until those files are committed by the product owner or normal repository workflow; this implementation does not commit or push.

## Live-test handling rules

1. Fakes are the default for local development and CI. Production configuration validation must reject all fake adapters.
2. Live tests are explicit commands and must name the target environment. They never run automatically in ordinary CI or from an untrusted pull request.
3. Use least-privilege test identities and isolated repositories/projects/buckets. Set cost or usage controls at the provider when available.
4. Generate secrets outside the repository, submit them through approved secret inputs, redact known values, and scan logs/artifacts afterward.
5. Do not place provider IDs or credentials in test snapshots. Use stable safe aliases and capture only the minimum evidence needed for acceptance.
6. After testing, reconcile and delete unintended webhooks, branches, servers, IPs, volumes, tokens, temporary auth directories, and stored artifacts. Rotate credentials that crossed a temporary development machine.
7. Record test date, tested adapter/protocol version, result, cleanup result, and evidence location without recording secret values.

## Gate checklist

- M1.1/M1.5 may complete when foundational versions and local images/actions/tools are pinned, private local S3 and cleanup contracts pass, and no external provider resource is required.
- M2–M8 packages may complete against conformance fakes when their package says live checks are optional. Record any live check separately.
- No live worker qualification may begin until the complete Hetzner inventory, TLS endpoint, worker image, and cleanup owner are ready.
- M9.6c cannot complete without named backup destinations, separated key recovery, and a successful isolated restore.
- M10.5 cannot complete without restore evidence, notices/SBOM, and qualified legal approval.
- M10.6 cannot complete without the dedicated live resources needed for the real Plane → Hetzner/Codex → GitHub → Plane lifecycle and verified cleanup.
