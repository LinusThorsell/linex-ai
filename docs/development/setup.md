# Development setup

M1.3 adds the first runnable Rust/Axum Manager shell, typed configuration, safe JSON tracing, truthful health checks, and deterministic API/client generation. PostgreSQL, Compose, providers, sessions, workers, and product UI remain in their owning later packages.

## Supported hosts

The root `shell.nix` supports x86-64 and ARM64 Linux (including NixOS and WSL2 with Nix) and macOS. Nix provides every required command-line package. Docker Engine or another compatible daemon must be running on the host for secret scanning; the Nix shell supplies the client only.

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

## Supported M1.3 commands

| Command               | Behavior                                                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `make help`           | List supported commands and explain that future targets fail.                                                                         |
| `make setup`          | Activate the integrity-pinned pnpm release, perform a frozen install, and fetch locked Cargo dependencies.                            |
| `make check-versions` | Assert exact Rust, Node.js, and pnpm versions plus required Rust components.                                                          |
| `make fmt`            | Format Rust and repository-owned text, JavaScript, TypeScript, and SvelteKit files.                                                   |
| `make fmt-check`      | Check the same formatting without modifying files.                                                                                    |
| `make lint`           | Validate pins and Cargo boundaries, compile and run Clippy for all Rust targets, then check ESLint, strict TypeScript, and SvelteKit. |
| `make build-ui`       | Build the route-less adapter-node service shell and its generated API client.                                                         |
| `make generate`       | Deterministically regenerate checked-in OpenAPI and the typed Fetch client.                                                           |
| `make generate-check` | Recreate both artifacts twice and check drift without rewriting tracked files.                                                        |
| `make test-unit`      | Run Rust unit, property, and compile-fail documentation tests plus repository policy and Make-target tests.                           |
| `make check-license`  | Verify PolyForm text/notices and all resolved Cargo and pnpm dependency licenses and provenance.                                      |
| `make check-secrets`  | Scan Git history and the working tree with digest-pinned Gitleaks.                                                                    |
| `make test`           | Run every meaningful M1.3 verification above, including generation drift.                                                             |

The required `dev`, `stop`, `test-integration`, `test-e2e`, `migrate`, `compose-smoke`, and `test-walking-skeleton` targets are present but return a nonzero status with their owning future work package. They must not be treated as available until real production-path checks exist.

## Environment files

`linex-manager` reads its typed `LINEX_` settings from the process environment; it does not implicitly load `.env`. `.env.example` exactly lists the schema with secret values and secret-file paths blank. See [Manager configuration](configuration.md) for requiredness, validation, and file-secret behavior.

Start the development server shell without a database or credentials:

```console
LINEX_ENVIRONMENT=development cargo run --locked -p linex-manager -- serve
```

The default listener is `127.0.0.1:8080`. `GET /health/live` returns 200. `GET /health/ready` intentionally returns 503 until M1.4 supplies the real PostgreSQL readiness probe. This shell does not expose a setting that bypasses that requirement. Stop the process with Ctrl-C or SIGTERM; Axum stops accepting work and drains in-flight HTTP requests.

See [the API contract guide](api-contract.md) for health, errors, correlation, and generation.

## Troubleshooting

- If a version check reports the host Node or missing Rust, confirm that the command is running inside `nix-shell`.
- If Corepack cannot download pnpm, verify network access and retry `make setup`; do not install an unpinned global pnpm.
- If the frozen install reports drift, do not delete or rewrite the lockfile casually. Follow the reviewed update procedure in `version-policy.md`.
- If `make generate-check` reports drift, inspect the Rust contract change and run `make generate`; never edit generated files directly.
- If Gitleaks cannot connect, start the host Docker daemon. Do not bypass `make check-secrets` or replace the digest with `latest`.
