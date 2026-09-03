# Development setup

M1.1 establishes a reproducible repository environment. It intentionally does not start an application or require an `.env` file, database, provider account, or credential.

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

`make setup` may use the network on the first run. It installs only the dependency graph in `pnpm-lock.yaml` and stores Corepack/pnpm caches under the ignored repository `.cache` directory. It does not create `.env` or request credentials.

## Supported M1.1 commands

| Command               | Behavior                                                                                                                            |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `make help`           | List supported commands and explain that future targets fail.                                                                       |
| `make setup`          | Activate the integrity-pinned pnpm release and perform a frozen install.                                                            |
| `make check-versions` | Assert exact Rust, Node.js, and pnpm versions plus required Rust components.                                                        |
| `make fmt`            | Format repository-owned text, JavaScript, TypeScript, and SvelteKit files. Rust formatting starts when M1.2 adds workspace members. |
| `make fmt-check`      | Check the same formatting without modifying files.                                                                                  |
| `make lint`           | Validate pins and boundaries, Cargo metadata, ESLint, strict TypeScript, and SvelteKit.                                             |
| `make build-ui`       | Build the route-less adapter-node service shell.                                                                                    |
| `make test-unit`      | Run repository policy and Make-target tests.                                                                                        |
| `make check-license`  | Verify PolyForm text/notices and all resolved dependency licenses.                                                                  |
| `make check-secrets`  | Scan Git history and the working tree with digest-pinned Gitleaks.                                                                  |
| `make test`           | Run every meaningful M1.1 verification above.                                                                                       |

The required `dev`, `stop`, `test-integration`, `test-e2e`, `generate`, `migrate`, `compose-smoke`, and `test-walking-skeleton` targets are present but return a nonzero status with their owning future work package. They must not be treated as available until real production-path checks exist.

## Environment files

No environment variable is consumed in M1.1. `.env.example` documents that boundary and contains no active assignments. Do not create or commit `.env` merely to run repository checks. M1.3 owns the typed `LINEX_` configuration schema and will replace this documentation-only baseline with validated, secret-safe examples.

## Troubleshooting

- If a version check reports the host Node or missing Rust, confirm that the command is running inside `nix-shell`.
- If Corepack cannot download pnpm, verify network access and retry `make setup`; do not install an unpinned global pnpm.
- If the frozen install reports drift, do not delete or rewrite the lockfile casually. Follow the reviewed update procedure in `version-policy.md`.
- If Gitleaks cannot connect, start the host Docker daemon. Do not bypass `make check-secrets` or replace the digest with `latest`.
