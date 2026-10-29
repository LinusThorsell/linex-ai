# Local Compose stack

M1.5 provides the one-command development stack, M2.1 adds a behavioral GitHub OAuth identity flow, M2.2 adds the complete browser-session/logout/CSRF path, M2.3 adds organization administration, M2.4 adds the project-role schema and API, and M2.5 completes current-table forced RLS and the Viewer-safe project projection against the same database and browser boundary. ADR-0016/M2R.3 completed the Rust-owned persistence migration, clean-database qualification, actionable abandoned-history rejection, and immutable migration freeze. Milestone 3 is unblocked under the implementation-plan package order and the permanent downstream database-boundary rules. From the repository root inside `nix-shell`, run:

```console
make dev
```

The current stack uses schema 13 and mounts a locally generated 32-byte AES-256-GCM key into
Manager. Keep that key alongside the preserved development database across
restarts. The availability-only Plane stub does not implement connection
discovery; Plane protocol qualification uses test-only TLS fixtures. See
[Plane connections](plane-connections.md) for the implemented flow and scope.

M3.5 adds the [project settings editor](project-settings.md); setup/provider
readiness and task execution retain their explicit later-package prerequisites.

The command requires Docker Engine and the exact Docker Compose version supplied by `shell.nix`. It renders the checked-in configuration before creating local inputs, generates synthetic credentials under ignored `.local/compose/secrets/` with mode `0600`, builds the pinned development images, starts in detached mode, and waits for every essential long-running and one-shot service. It fails rather than skipping if Docker or Compose is unavailable.

The direct endpoints are:

- Manager liveness/readiness: `http://127.0.0.1:8080/health/live` and `/health/ready`
- Manager UI development server and HMR: `http://127.0.0.1:5173`
- behavioral GitHub OAuth fake health: `http://127.0.0.1:18081/health`
- optional proxy-parity edge: `http://127.0.0.1:8088`

Override those host ports with `LINEX_MANAGER_PORT`, `LINEX_UI_PORT`, `LINEX_GITHUB_OAUTH_PORT`, and `LINEX_PROXY_PORT`. Every published port remains explicitly bound to `127.0.0.1`. PostgreSQL, object storage, and availability-only fake-service ports have no host binding. The OAuth authorization URL uses `github-oauth.localhost` so host-only Manager cookies are not sent to the fake; `.localhost` is a browser loopback name.

## Service and dependency graph

```text
postgres (healthy)
  -> postgres-bootstrap (success)
       -> manager-migrate (success)
            -> manager (ready) <----> github-oauth-fake (behavioral identity only)
                 -> optional traefik (healthy)
manager-ui (healthy/HMR) --------------------^

object-store (healthy)
  -> object-store-init (success)

fake-plane    fake-github    fake-hetzner    fake-codex
(four independent availability-only WireMock identities, unchanged)
```

The smoke overlay adds `postgres-contract` after migration, `object-roundtrip` after bucket initialization, and `stack-probe` after Manager, UI, and fake-service health. One-shot success is checked explicitly; normal Manager startup never runs migrations.

## Isolation and storage

| Network                   | Members                                                             | Host/public exposure                                                                  |
| ------------------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `database` (internal)     | PostgreSQL, bootstrap, migrator, Manager, PostgreSQL smoke contract | none                                                                                  |
| `storage` (internal)      | VersityGW, bucket initializer, object round-trip probe              | none; Manager is deliberately absent until the production S3 adapter's owning package |
| `providers` (internal)    | four WireMock identities and the smoke availability probe           | none; Manager is deliberately absent                                                  |
| `github-oauth` (internal) | Manager and behavioral OAuth fake                                   | none; only token/profile/email server calls                                           |
| `github-oauth-browser`    | behavioral OAuth fake only                                          | one reviewed loopback authorization/health port; Manager is absent                    |
| `edge`                    | Manager, UI, optional Traefik, smoke probe                          | only reviewed loopback bindings                                                       |

Named volumes persist PostgreSQL and object data, Cargo registry/Git/target state, root/UI `node_modules`, and SvelteKit build state. Repository source is mounted read-only. Containers use read-only root filesystems, bounded writable `tmpfs` mounts, PID limits, `no-new-privileges`, and dropped capabilities. All services run as the host UID/GID except the unmodified PostgreSQL entrypoint, which receives only the small capability set it needs to initialize its named volume. No service is privileged or uses host networking, and no Docker socket is mounted.

## PostgreSQL bootstrap and migration

The stack reuses the ADR-0006 PostgreSQL 18.6 tag and digest. Its local-only bootstrap may create and rotate only these synthetic identities:

- `linex_local_operator`: database owner created by the official image and used only by bootstrap/contracts;
- `linex_local_migrator`: `LOGIN NOINHERIT`, no elevated attributes or memberships;
- `linex_runtime`: fixed `NOLOGIN INHERIT` capability role;
- `linex_local_manager`: constrained `LOGIN INHERIT`, with only non-settable/non-admin membership in `linex_runtime`.

`postgres-bootstrap` proves the role attributes and grants before `manager-migrate` starts. The PostgreSQL health check uses loopback TCP so the image's socket-only temporary initialization server cannot release dependent services. Bootstrap also bounds and retries only PostgreSQL's unavailable/lost-connection status after that gate; credential-file, SQL, and role-contract failures remain immediate and fail closed. The migrator alone mounts both `database_runtime_url` and `database_migration_url`; it applies and verifies schema version 13. The Manager mounts only `database_runtime_url`, performs the normal readiness contract, and never owns, creates, migrates, repairs, or bypasses RLS. Plain PostgreSQL traffic is accepted only on the Compose-internal development network. Production still requires `sslmode=verify-full`, operator-owned role provisioning, and the rollout in [PostgreSQL operations](../operations/postgresql.md); the disposable integration suite continues to prove both runtime and migration TLS contracts.

The behavioral fake returns GitHub numeric ID `4242424242`, which is the only
local configured platform administrator, and the verified email
`local.user@example.invalid`. Sign in, follow the no-access administration
link, and create an organization with that exact email as first Owner. The
allowlist is fixed in checked-in local Compose configuration and is not a
database bootstrap value.

## Hot reload and UI HMR

The Manager development image contains the exact Rust toolchain and digest/checksum-pinned Watchexec 2.5.1. Image build fetches the locked Cargo graph; normal container startup performs no installation or dependency resolution. Watchexec watches workspace manifests, Rust crates, and migrations, then restarts only `cargo run --offline --locked -p linex-manager -- serve`. A shared target volume retains compilation output.

The UI image installs the frozen pnpm lockfile during image build and seeds named `node_modules` volumes at first start. It records a fingerprint of the workspace manifests and lockfile in the image and reseeds only those generated dependency volumes when a rebuilt image detects a stale fingerprint. Normal startup runs the existing workspace's Vite server directly; it does not run `pnpm install`. Source remains read-only while named volumes provide `node_modules` and `.svelte-kit`; dependency reseeding never touches PostgreSQL, object storage, or repository source. The smoke suite verifies the development CSP/header policy, opens Vite's origin- and token-protected WebSocket transport, changes only a temporary checkout's `app.html`, and requires an HMR frame.

## Private local S3 service

ADR-0007 replaces the archived/vulnerable MinIO Community Edition development image with digest-pinned VersityGW 1.7.0, Apache-2.0 licensed. This is a local/CI implementation choice only; production remains generic private S3-compatible storage and is not selected here. The reviewed release has no published GitHub Security Advisory affecting it as of 2026-09-04. Residual risks are a younger upstream, incomplete production hardening evidence, upstream-image dependencies, and the intentionally plaintext internal development endpoint. These are bounded by local-only use, digest pinning, no host port, a private bucket contract, and separate later live qualification.

`object-store-init` idempotently creates one shared `linex-local-artifacts` bucket and verifies that no public bucket policy exists. It never grants an ACL or anonymous policy. The narrow repository-owned SigV4 smoke client then:

1. creates a unique opaque test key;
2. uploads fixed synthetic bytes;
3. downloads and SHA-256-compares the bytes;
4. proves anonymous download returns 401 or 403;
5. deletes only that exact object and proves it is absent.

This client is test tooling, not the production S3 adapter deferred to M3.1 and later object-storage packages.

## Fake services and proxy parity

The four WireMock containers expose only `GET /health` on the internal providers network. Their response explicitly says `scope: availability-only`, `providerContractConformance: false`, and `implementationComplete: false`. They do not implement Plane, GitHub repository integration, Hetzner, or Codex behavior, are not Manager configuration choices, and are unreachable from the Manager. M3.1 adds the broader provider-neutral ports and isolated Rust behavioral fakes/conformance suites in test support; see [provider contracts](provider-contracts.md). The Compose availability stubs are unchanged.

M2.1 adds one separate, narrowly scoped behavioral OAuth fake. It validates the exact authorization parameters and S256 challenge, redirects with a one-use code, validates the code/verifier/client/callback tuple, and returns synthetic authenticated-user and verified-email responses with the exact granted scopes. It has no repository endpoint or real credential. Manager's development configuration selects it explicitly; production configuration rejects fake mode and arbitrary endpoints. See [GitHub OAuth identity](github-oauth.md).

For local HTTP routing parity:

```console
PROFILES=proxy make dev
```

Traefik uses only checked-in static/file-provider configuration. It has no Docker provider/socket, API, dashboard, or administrative port. `/api/*`, `/webhooks/*`, `/worker/*`, and `/health/*` route to Manager; all other paths route to the UI. The fixed development edge address `172.30.0.10` exactly matches the default Manager trusted-proxy CIDR. The smoke harness supplies a collision-free private subnet, proxy address, and exact `/32` trust value without changing host exposure. Traefik rejects forwarded headers from untrusted peers and removes caller-supplied `Forwarded`/`X-Forwarded-*` fields before its proxy layer supplies edge metadata, so client spoofing cannot become authoritative. This profile is local HTTP only; production TLS/Let's Encrypt remains M9.6b.

## Stop, restart, and reset

```console
make stop
make dev
```

`make stop` stops the `linex-dev` containers without deleting named volumes or generated local credentials. PostgreSQL receives the stop signal directly as PID 1 and exits cleanly without crash recovery on the next start. A later `make dev` reuses both data and credentials intentionally.

Reset is destructive only to the fixed local project and requires an explicit phrase:

```console
make reset-local
# type: reset linex-dev
```

For non-interactive local automation, use `CONFIRM=reset-linex-dev make reset-local`. The command refuses project overrides, runs Compose `down --volumes` for exactly `linex-dev`, and removes exactly `.local/compose`; it never prunes Docker, removes images, uses a volume glob, or touches another Compose project. Do not use reset when the local PostgreSQL or object data must be preserved.

The ADR-0016 rewrite makes every database created from pre-M2R migrations 1–8
intentionally incompatible. Before applying anything, the migration command
holds SQLx's database advisory lock and compares the installed history with an
independently pinned set of 83647b5 checksums. Only an exact successful prefix
that diverges from the current baseline emits the disposable pre-M2R reset
guidance. Corrupt, failed, mixed, gapped, reordered, and newer histories keep a
generic `migration_failed` result; readiness always keeps the same public 503
`{"status":"not_ready"}` response. Never repair `_sqlx_migrations`, copy old
checksums, or create an upgrade shim. Confirm that the target is the disposable
`linex-dev` project before resetting. M2R.3 fixes the rewritten filenames, raw
bytes, and exact executable Rust bindings with an enforced manifest; every
later schema change is a new forward migration numbered 9 or later. The
one-time explicitly confirmed `linex-dev` reset and clean schema-8 bootstrap
passed on 2026-09-09; it is acceptance evidence for the unreleased rewrite,
not a production upgrade strategy.

## Verification

`make compose-smoke` copies a clean checkout to a unique temporary directory, proves Compose renders before hidden local files exist, chooses unique loopback ports, a unique project name, and a private `/24` that does not overlap existing Docker IPAM allocations, then runs the complete migration/readiness/HMR/S3/fake/proxy/security/persistence contract. It proves PostgreSQL exits with status zero and restarts without crash recovery. A `finally`-equivalent cleanup removes only resources labelled with that exact project, including after SIGINT, SIGTERM, or failure, then asserts no matching containers, networks, or volumes remain.

`make test-e2e` starts its own disposable PostgreSQL, migrator, Manager, UI, and behavioral OAuth fake on a probed collision-free private edge subnet, then runs pinned Chromium through the real cross-origin authorization callback, generated-client completion, CSRF acquisition, two atomic organization creations, audited admin entry, organization suspension, safe multi-organization switching, final-Owner protection, and committed logout. It asserts shadcn-svelte registry slots, keyboard and mobile operation, host-only cookie isolation/clearing, clean URLs, authenticated `/me`, central CSRF on every unsafe organization route, no persistent CSRF storage, token-free multi-tab logout notification, outage-safe errors/request IDs, suspended-organization state, and axe accessibility. It uses only synthetic credentials and does not claim the M4.7 task walking skeleton exists.

Useful commands:

```console
make compose-smoke
make compose-smoke-failure
make test-e2e
LINEX_SMOKE_INJECT_FAILURE=1 make compose-smoke # expected nonzero; exact cleanup still required
docker compose -f deploy/compose/compose.yaml -p linex-dev logs -f
```

Docker or Compose unavailability is a visible failure, never a skip. The harness scans bounded logs, diagnostics, and generated files for every generated credential canary before cleanup on both success and failure. `make compose-smoke-failure` deliberately writes a generated canary only inside its disposable checkout, requires that scan to detect it without echoing its value, expects the injected nonzero result, and proves exact cleanup.
