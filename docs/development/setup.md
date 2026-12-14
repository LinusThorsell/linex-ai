# Development setup

M1.5 completes the foundation milestone with a hardened local Compose stack and fork-safe CI around PostgreSQL persistence, explicit migration, fail-closed RLS, readiness, and generated API contracts. M2.1 adds GitHub OAuth identity and the final opaque session format. M2.2 completes its server-side renewal, rotation/invalidation, synchronizer-CSRF, logout UI, and browser-header lifecycle. M2.3 adds organizations, Owner/Member administration, exact-email admission, suspension, minimum durable audit, and the first tenant/admin UI. M2.4 adds the minimal project authorization root, persistent Operator/Developer/Viewer assignments, capability-specific grants, durable authorization generations, delayed-effect rechecks, and project-role APIs. M2.5 forces RLS on every current product table, splits ordinary and platform repository ports, adds structurally distinct Viewer/Developer projections, a minimal Viewer-safe project API, persistence-derived object/subscription authorization seams, and a non-optional tenant-job scope. It intentionally adds no role UI before M3.4 provides product-created projects and no durable jobs, object storage, or SSE endpoints before their owning packages.

M2R.3 completed the ADR-0016 hard gate on 2026-09-09: the Rust-owned boundary,
parity/isolation qualification, query-plan audit, raw-byte migration freeze, explicitly confirmed
fixed-project reset, and clean schema-8 bootstrap all passed. Milestone 3 may now begin in the
implementation-plan order; migrations 1–8 remain immutable.

M3.2 adds organization Plane connections and the prerequisite AES-256-GCM keyring.
The local helper generates a mounted 32-byte development encryption key and
The current Manager uses schema 13 after the explicit migrator. See
[Plane connections](plane-connections.md) for workspace selection, write-only
keys, safe health, durable polling, shared limits, and the M5.1 rotation split.
M3.5 adds [immutable project settings](project-settings.md), conditional saves,
configuration history and bounded Bash syntax validation. Migrations 1–13 are
frozen; later SQL corrections require migration 14 or higher.
Production supplies independent mounted active/previous key material; never copy
the local synthetic key into a deployment.

## Supported hosts

The root `shell.nix` supports x86-64 and ARM64 Linux (including NixOS and WSL2 with Nix) and macOS. Nix provides every required command-line package, including OpenSSL and the exact Docker Compose CLI. Docker Engine or another compatible daemon must be running for the local stack, secret scanning, PostgreSQL integration, and Compose/E2E tests; the daemon itself remains a host prerequisite.

Enter the environment from the repository root:

```console
nix-shell
```

The shell fixes Nixpkgs to an immutable revision, installs the official Node.js 24.20.0 archive with a platform checksum, supplies the pinned Chromium used by Playwright, supplies `rustup`, and lets `rust-toolchain.toml` resolve Rust 1.98.1 with Clippy and rustfmt. Corepack resolves pnpm from the integrity-bearing `packageManager` field.

## First checkout

Inside `nix-shell`:

```console
make setup
make check-versions
make test
```

`make setup` may use the network on the first run. It installs the dependency graph in `pnpm-lock.yaml`, fetches the dependency graph locked in `Cargo.lock`, and stores Corepack/pnpm caches under the ignored repository `.cache` directory. It does not create `.env` or request credentials.

## Supported commands

| Command                      | Behavior                                                                                                                                                          |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `make help`                  | List supported commands and explain that future targets fail.                                                                                                     |
| `make setup`                 | Activate the integrity-pinned pnpm release, perform a frozen install, and fetch locked Cargo dependencies.                                                        |
| `make check-versions`        | Assert exact Rust, Node.js, pnpm, Docker Compose, Chromium, and required Rust-component versions.                                                                 |
| `make fmt`                   | Format Rust and repository-owned text, JavaScript, TypeScript, and SvelteKit files.                                                                               |
| `make fmt-check`             | Check the same formatting without modifying files.                                                                                                                |
| `make lint`                  | Validate pins, frozen migrations, and code/database boundaries; compile and run Clippy for all Rust targets; then check ESLint, strict TypeScript, and SvelteKit. |
| `make build-ui`              | Build the adapter-node login/no-access UI and its generated API client.                                                                                           |
| `make generate`              | Deterministically regenerate checked-in OpenAPI and the typed Fetch client.                                                                                       |
| `make generate-check`        | Recreate both artifacts twice and check drift without rewriting tracked files.                                                                                    |
| `make test-unit`             | Run Rust unit, property, and compile-fail documentation tests plus repository policy and Make-target tests.                                                       |
| `make test-integration`      | Start pinned PostgreSQL and run migration, role, RLS, readiness, identity/session, concurrency, and TLS contracts with exact cleanup.                             |
| `make migrate`               | Run the explicit Manager migrator using both configured database identities; never creates production roles or databases.                                         |
| `make dev`                   | Generate synthetic local secrets, build/start the detached Compose stack, and wait for its complete ready state.                                                  |
| `make stop`                  | Stop the fixed `linex-dev` project without removing credentials, volumes, or persisted development data.                                                          |
| `make reset-local`           | After an exact interactive or environment confirmation, remove only `linex-dev` resources/data and generated local credentials.                                   |
| `make compose-smoke`         | Run the isolated migration, health, HMR, private S3, fake, proxy, OAuth availability, lifecycle, leak, and cleanup contract.                                      |
| `make compose-smoke-failure` | Inject a bounded canary-file failure and prove safe diagnostics plus exact cleanup.                                                                               |
| `make test-e2e`              | Generate fresh SvelteKit metadata, then run the real cross-origin OAuth/session/logout, keyboard, and accessibility checks.                                       |
| `make check-license`         | Verify PolyForm text/notices and all resolved Cargo and pnpm dependency licenses and provenance.                                                                  |
| `make check-secrets`         | Scan Git history and the working tree with digest-pinned Gitleaks.                                                                                                |
| `make test`                  | Run every meaningful verification above, including PostgreSQL integration, Compose/E2E, policy, scans, and generation drift.                                      |

`make test-walking-skeleton` runs the M4.7 fake-backed production path against
a freshly migrated PostgreSQL instance.

## Local stack

Start and wait for the complete detached stack:

```console
make dev
```

Use Manager directly at `http://127.0.0.1:8080` and the UI/HMR server at `http://127.0.0.1:5173`. Internal PostgreSQL, object-storage, and fake ports are not published. To add the local HTTP routing-parity edge at `http://127.0.0.1:8088`, run `PROFILES=proxy make dev`. The proxy is not a production TLS deployment.

Stop without data loss using `make stop`. Read [the local stack guide](local-stack.md) before using `make reset-local`; reset removes only the fixed local project after explicit confirmation, but its PostgreSQL/object data and generated local credentials cannot be recovered through Linex. The migration command recognizes only an exact successful prefix of the independently pinned pre-M2R 83647b5 checksums that diverges from the current baseline and then points operators to that scoped reset guide. Corrupt, failed, mixed, gapped, reordered, or newer histories retain the generic failure and must be investigated rather than reset automatically. Do not repair migration history or expect an upgrade path. Migrations 1–8 and their executable Rust bindings are pinned by the M2R.3 freeze manifest, and every subsequent schema change starts at migration 9. Normal development never requires a repository `.env`.

## Continuous integration

`.github/workflows/ci.yml` separates attributable jobs for format/version checks, lint/repository policy, unit tests, generation drift/UI build, PostgreSQL integration, browser OAuth E2E, Compose success/failure smoke, dependency/licenses, and secret scanning. Every job enters the same immutable Nix shell and calls the documented Make targets with frozen Cargo/pnpm resolution; CI does not maintain a second toolchain. The workflow's `NIX_PATH` points to the same recorded immutable Nixpkgs revision as `shell.nix`, so `nix-shell` resolves its build shell without an unpinned channel or host-Bash fallback. CI deliberately uses no dependency cache or artifact transfer, trading repeated setup time for a smaller untrusted-PR state and poisoning surface.

The workflow is safe for fork pull requests: top-level permissions are only `contents: read`, job-level overrides are forbidden, checkout persistence is disabled, no job reads repository/provider secrets, `pull_request_target` is prohibited, and every nonlocal action must exactly match a reviewed source and commit in `tooling/pins.json`. Every job has a timeout, and concurrency cancels obsolete runs. It cannot publish/login to a registry, push commits, mutate a PR, or access production/provider credentials. Repository tests reject dot/bracket secret access, unrecorded full-SHA actions, persisted checkout credentials, and permission regressions. The Compose job uses only generated synthetic values and unique project resources.

Seventeen parallel jobs cover the PostgreSQL contracts, Manager HTTP verticals,
and the walking skeleton. Each gets a disposable database and a 15-minute job
limit. The
[CI test inventory](ci-test-inventory.md) records the cases in each job, why they
run, and how to reproduce a shard. PostgreSQL command deadlines apply to the
whole test process group, including nested fixtures. The isolated GitHub HTTP
vertical and walking skeleton each have seven minutes for their full scenario.
Plane admission uses GitHub's Ubuntu 24.04 ARM runner after repeated x64 runner
shutdowns. It uses the same pinned PostgreSQL image index and Nix shell.
CI runs three browser shards
with one isolated stack each. The browser harness allows 10 minutes for
Playwright after stack readiness.

## Environment files

`linex-manager` reads its typed `LINEX_` settings from the process environment; it does not implicitly load `.env`. `.env.example` exactly lists the schema with secret values and secret-file paths blank. Compose uses separately generated, local-only mounted files under ignored `.local/compose/`; it never interpolates those values into the YAML, image layers, or command line. See [Manager configuration](configuration.md) for requiredness, validation, and file-secret behavior.

Start the development server without a database to inspect liveness and the fail-closed readiness response:

```console
LINEX_ENVIRONMENT=development cargo run --locked -p linex-manager -- serve
```

The default listener is `127.0.0.1:8080`. `GET /health/live` returns 200 and `GET /health/ready` returns 503 without a database. With a compatible migrated database and verified runtime role, readiness returns 200. The normal service path never migrates. Stop the process with Ctrl-C or SIGTERM; Axum stops accepting work and drains in-flight HTTP requests.

Run the self-contained database suite with:

```console
make test-integration
```

It performs a bounded locked Manager build before starting its service-liveness deadline, pulls the digest-pinned PostgreSQL 18.6 image, generates an ephemeral certificate chain and synthetic credentials, invokes `make migrate`, runs the ignored Rust database contract, then removes only its uniquely named container, network, and temporary files. A real Manager startup failure includes bounded output only after credential-canary checks. Docker unavailability, PostgreSQL startup failure, cleanup failure, or zero database cases is an error rather than a skip.

Production and shared environments must be provisioned by an operator before running:

```console
LINEX_ENVIRONMENT=production \
LINEX_DATABASE_URL_FILE=/run/secrets/linex-runtime-url \
LINEX_DATABASE_MIGRATION_URL_FILE=/run/secrets/linex-migration-url \
make migrate
```

The URL files are examples of deployment-owned secret paths and are not repository files. See [PostgreSQL operations](../operations/postgresql.md) for the exact prerequisite role model and rollout order.

See [the API contract guide](api-contract.md) for health, errors, correlation,
and generation, and [browser sessions and request security](browser-security.md)
for authenticated route composition, CSRF, cookies, failures, and headers.

## Troubleshooting

- If a version check reports the host Node or missing Rust, confirm that the command is running inside `nix-shell`.
- If Corepack cannot download pnpm, verify network access and retry `make setup`; do not install an unpinned global pnpm.
- If the frozen install reports drift, do not delete or rewrite the lockfile casually. Follow the reviewed update procedure in `version-policy.md`.
- If `make generate-check` reports drift, inspect the Rust contract change and run `make generate`; never edit generated files directly.
- If Gitleaks cannot connect, start the host Docker daemon. Do not bypass `make check-secrets` or replace the digest with `latest`.
- If `make test-integration` cannot connect to Docker or pull the pinned image, restore the documented daemon/network prerequisite; the suite intentionally does not skip.
- If `make dev` reports a Compose version mismatch, re-enter `nix-shell`; do not substitute an unreviewed Compose plugin.
- If an essential one-shot fails, inspect bounded service logs without shell tracing or environment dumps. Do not copy generated `.local/compose` credentials into a bug report.
- If a smoke test is interrupted, its signal handler attempts exact cleanup and the harness verifies labels afterward. Manually investigate only its printed unique `linex-smoke-*` project name; never use Docker-wide prune.
