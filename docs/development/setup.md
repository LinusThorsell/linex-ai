# Development setup

M1.4 adds the PostgreSQL persistence adapter, forward-only migrations, separate role checks, fail-closed RLS, real database readiness, and an isolated PostgreSQL/TLS integration harness to the existing Manager foundation. Compose, providers, sessions, business repositories, workers, and product UI remain in their owning later packages.

## Supported hosts

The root `shell.nix` supports x86-64 and ARM64 Linux (including NixOS and WSL2 with Nix) and macOS. Nix provides every required command-line package, including OpenSSL. Docker Engine or another compatible daemon must be running for secret scanning and PostgreSQL integration tests; the Nix shell supplies the client only.

Enter the environment from the repository root:

```console
nix-shell
```

The shell fixes Nixpkgs to an immutable revision, installs the official Node.js 24.20.0 archive with a platform checksum, supplies `rustup`, and lets `rust-toolchain.toml` resolve Rust 1.98.1 with Clippy and rustfmt. Corepack resolves pnpm from the integrity-bearing `packageManager` field.

## First checkout

Inside `nix-shell`:

```console
make setup
make check-versions
make test
```

`make setup` may use the network on the first run. It installs the dependency graph in `pnpm-lock.yaml`, fetches the dependency graph locked in `Cargo.lock`, and stores Corepack/pnpm caches under the ignored repository `.cache` directory. It does not create `.env` or request credentials.

## Supported M1.4 commands

| Command                 | Behavior                                                                                                                              |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `make help`             | List supported commands and explain that future targets fail.                                                                         |
| `make setup`            | Activate the integrity-pinned pnpm release, perform a frozen install, and fetch locked Cargo dependencies.                            |
| `make check-versions`   | Assert exact Rust, Node.js, and pnpm versions plus required Rust components.                                                          |
| `make fmt`              | Format Rust and repository-owned text, JavaScript, TypeScript, and SvelteKit files.                                                   |
| `make fmt-check`        | Check the same formatting without modifying files.                                                                                    |
| `make lint`             | Validate pins and Cargo boundaries, compile and run Clippy for all Rust targets, then check ESLint, strict TypeScript, and SvelteKit. |
| `make build-ui`         | Build the route-less adapter-node service shell and its generated API client.                                                         |
| `make generate`         | Deterministically regenerate checked-in OpenAPI and the typed Fetch client.                                                           |
| `make generate-check`   | Recreate both artifacts twice and check drift without rewriting tracked files.                                                        |
| `make test-unit`        | Run Rust unit, property, and compile-fail documentation tests plus repository policy and Make-target tests.                           |
| `make test-integration` | Start the pinned PostgreSQL 18.6 container and run migration, role, RLS, readiness, and TLS contracts with exact cleanup.             |
| `make migrate`          | Run the explicit Manager migrator using both configured database identities; never creates production roles or databases.             |
| `make check-license`    | Verify PolyForm text/notices and all resolved Cargo and pnpm dependency licenses and provenance.                                      |
| `make check-secrets`    | Scan Git history and the working tree with digest-pinned Gitleaks.                                                                    |
| `make test`             | Run every meaningful M1.4 verification above, including PostgreSQL integration and generation drift.                                  |

The required `dev`, `stop`, `test-e2e`, `compose-smoke`, and `test-walking-skeleton` targets remain nonzero deferred targets with their owning future work package. `test-integration` and `migrate` are real M1.4 targets.

## Environment files

`linex-manager` reads its typed `LINEX_` settings from the process environment; it does not implicitly load `.env`. `.env.example` exactly lists the schema with secret values and secret-file paths blank. See [Manager configuration](configuration.md) for requiredness, validation, and file-secret behavior.

Start the development server without a database to inspect liveness and the fail-closed readiness response:

```console
LINEX_ENVIRONMENT=development cargo run --locked -p linex-manager -- serve
```

The default listener is `127.0.0.1:8080`. `GET /health/live` returns 200 and `GET /health/ready` returns 503 without a database. With a compatible migrated database and verified runtime role, readiness returns 200. The normal service path never migrates. Stop the process with Ctrl-C or SIGTERM; Axum stops accepting work and drains in-flight HTTP requests.

Run the self-contained database suite with:

```console
make test-integration
```

It pulls the digest-pinned PostgreSQL 18.6 image, generates an ephemeral certificate chain and synthetic credentials, invokes `make migrate`, runs the ignored Rust database contract, then removes only its uniquely named container, network, and temporary files. Docker unavailability, PostgreSQL startup failure, cleanup failure, or zero database cases is an error rather than a skip.

Production and shared environments must be provisioned by an operator before running:

```console
LINEX_ENVIRONMENT=production \
LINEX_DATABASE_URL_FILE=/run/secrets/linex-runtime-url \
LINEX_DATABASE_MIGRATION_URL_FILE=/run/secrets/linex-migration-url \
make migrate
```

The URL files are examples of deployment-owned secret paths and are not repository files. See [PostgreSQL operations](../operations/postgresql.md) for the exact prerequisite role model and rollout order.

See [the API contract guide](api-contract.md) for health, errors, correlation, and generation.

## Troubleshooting

- If a version check reports the host Node or missing Rust, confirm that the command is running inside `nix-shell`.
- If Corepack cannot download pnpm, verify network access and retry `make setup`; do not install an unpinned global pnpm.
- If the frozen install reports drift, do not delete or rewrite the lockfile casually. Follow the reviewed update procedure in `version-policy.md`.
- If `make generate-check` reports drift, inspect the Rust contract change and run `make generate`; never edit generated files directly.
- If Gitleaks cannot connect, start the host Docker daemon. Do not bypass `make check-secrets` or replace the digest with `latest`.
- If `make test-integration` cannot connect to Docker or pull the pinned image, restore the documented daemon/network prerequisite; the suite intentionally does not skip.
