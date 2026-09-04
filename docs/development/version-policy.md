# Toolchain and dependency version policy

Versions are reviewed implementation artifacts rather than timeless product policy. Every active tool, direct dependency, package manager, and container image is fixed in a machine-readable file and checked against `tooling/pins.json`.

## Active M1.4 pins

| Item            | Pin                                                                               | Authoritative file                           | Primary source                                                                                                                                                        |
| --------------- | --------------------------------------------------------------------------------- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Rust            | 1.98.1, Cargo 1.98.1, Clippy 0.1.98, rustfmt 1.9.0-stable                         | `rust-toolchain.toml`                        | <https://blog.rust-lang.org/2026/09/03/Rust-1.98.1/>                                                                                                                  |
| Node.js         | 24.20.0 LTS                                                                       | `.node-version`, `package.json`, `shell.nix` | <https://nodejs.org/en/blog/release/v24.20.0>                                                                                                                         |
| pnpm            | 11.25.0 plus SHA-512 integrity                                                    | `package.json`, `pnpm-lock.yaml`             | <https://registry.npmjs.org/pnpm/11.25.0>                                                                                                                             |
| Nixpkgs         | `9387b3fcc0c23c86661636da63faabad4235a0a6`                                        | `shell.nix`                                  | <https://github.com/NixOS/nixpkgs/tree/9387b3fcc0c23c86661636da63faabad4235a0a6>                                                                                      |
| Gitleaks        | 8.30.1 plus OCI digest                                                            | `Makefile`, `tooling/pins.json`              | <https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1>                                                                                                           |
| PostgreSQL      | `18.6-trixie` plus OCI digest                                                     | `tooling/pins.json`                          | [PostgreSQL 18 documentation](https://www.postgresql.org/docs/18/) and [Docker Official Image](https://github.com/docker-library/docs/blob/master/postgres/README.md) |
| OpenAPI TS      | `@hey-api/openapi-ts` 0.99.0                                                      | `package.json`, `pnpm-lock.yaml`             | <https://heyapi.dev/docs/openapi/typescript/get-started>                                                                                                              |
| PolyForm Shield | 1.0.0, SHA-256 `56328093d57c87dcf2811ddcc824caf2723a07ffc332e6fbe4f9f108a2893a91` | `LICENSE`, `tooling/pins.json`               | <https://github.com/polyformproject/polyform-licenses/blob/1.0.0/PolyForm-Shield-1.0.0.md>                                                                            |

The exact SvelteKit, Svelte, adapter-node, Vite, TypeScript, ESLint, and Prettier dependency versions are declared in `package.json` and `manager-ui/package.json`, mirrored by `tooling/pins.json`, and resolved by `pnpm-lock.yaml`.

The M1.4 Rust crates are exact-pinned in the workspace manifest, mirrored with their approved features, licenses, and upstream repositories in `tooling/pins.json`, and transitively fixed by `Cargo.lock`:

| Crate        | Version | Enabled features               | Purpose                                      |
| ------------ | ------- | ------------------------------ | -------------------------------------------- |
| `uuid`       | 1.26.0  | `std`, `v7`                    | UUIDv7 validation and process-local ordering |
| `time`       | 0.3.55  | `std`, `formatting`, `parsing` | Canonical RFC 3339 UTC timestamps            |
| `serde`      | 1.0.229 | `std`                          | Explicit primitive serialization contracts   |
| `thiserror`  | 2.0.20  | none                           | Layer-owned typed Rust errors                |
| `proptest`   | 1.11.0  | `std` (development only)       | Primitive property tests                     |
| `serde_json` | 1.0.151 | `std`                          | Canonical OpenAPI and serialization tests    |

The outer Manager and PostgreSQL adapter use these dependencies. None enters `linex-domain` or `linex-application`; repository checks enforce the exact Manager → persistence → application/domain direction.

| Crate                                      | Version | Enabled features                                                                       | Purpose                                                                        |
| ------------------------------------------ | ------: | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `axum`                                     |   0.8.9 | `http1`, `json`, `matched-path`, `tokio`                                               | HTTP router/server boundary                                                    |
| `tokio`                                    |  1.53.1 | `macros`, `net`, `rt-multi-thread`, `signal`, `sync`, `time`                           | Manager runtime and graceful signals                                           |
| `tower`                                    |   0.5.3 | `util` (development only)                                                              | Router/service contract tests                                                  |
| `tower-http`                               |   0.7.1 | `sensitive-headers`                                                                    | Mark auth/cookie request and response headers sensitive                        |
| `tracing`                                  |  0.1.44 | `std`                                                                                  | Structured events                                                              |
| `tracing-subscriber`                       |  0.3.23 | `env-filter`, `fmt`, `json`, `registry`, `std`                                         | JSON stdout and allowlisted filtering                                          |
| `utoipa`                                   |   5.5.0 | `macros`                                                                               | Rust-owned OpenAPI annotations                                                 |
| `url`                                      |   2.5.8 | `std`                                                                                  | Typed URL validation                                                           |
| `ipnet`                                    |  2.12.1 | `std`                                                                                  | Canonical trusted-proxy CIDRs                                                  |
| `zeroize`                                  |   1.9.0 | `alloc`                                                                                | Zeroizing secret storage                                                       |
| [`sqlx`](https://docs.rs/sqlx/0.9.0/sqlx/) |   0.9.0 | `migrate`, `postgres`, `runtime-tokio`, `time`, `tls-rustls-ring-native-roots`, `uuid` | PostgreSQL pool, migrations, typed values, and verified TLS inside the adapter |

`serde` and `serde_json` are also direct Manager dependencies. `serde_json` is a normal Manager dependency because canonical OpenAPI emission occurs at runtime in the `openapi` command, while it remains development-only for the inner library crates.

`@hey-api/openapi-ts` 0.99.0 is MIT-licensed and comes from <https://github.com/hey-api/hey-api/tree/main/packages/openapi-ts>. Its exact package and transitive integrity values are fixed by `pnpm-lock.yaml`; the repository invokes its TypeScript, SDK, and bundled Fetch-client plugins. Two-run byte comparison guards deterministic behavior. The generator requires no new host package: Node, Corepack, pnpm, Cargo, and Prettier already come from the pinned Nix/pnpm environment.

The pinned Fetch template uses four internal explicit-`any` annotations for response/body normalization. ESLint disables only `@typescript-eslint/no-explicit-any` and only under the generated directory; all other lint rules and strict TypeScript compilation still apply. A repository-policy test keeps that exception scoped away from handwritten code.

All direct Rust dependencies resolve from crates.io and use approved MIT and/or Apache-2.0 expressions. Their exact license strings and upstream repositories are checked from Cargo metadata against `tooling/pins.json`.

ADR-0006's database choices were checked against the PostgreSQL 18 primary documentation for [row-security policy and owner bypass](https://www.postgresql.org/docs/18/ddl-rowsecurity.html), [transaction-local `set_config`](https://www.postgresql.org/docs/18/functions-admin.html#FUNCTIONS-ADMIN-SET), and [role attributes](https://www.postgresql.org/docs/18/role-attributes.html), plus SQLx 0.9.0's [`Migrator`](https://docs.rs/sqlx/0.9.0/sqlx/migrate/struct.Migrator.html), [`PgConnectOptions`](https://docs.rs/sqlx/0.9.0/sqlx/postgres/struct.PgConnectOptions.html), and [`PgSslMode`](https://docs.rs/sqlx/0.9.0/sqlx/postgres/enum.PgSslMode.html) contracts. The live pinned-image suite remains the decisive check for driver/server-sensitive behavior.

## Resolution rules

- Direct dependency specifications must be one exact version. Ranges, dist-tags, and unpinned Git references fail repository checks.
- `pnpm-lock.yaml` fixes every transitive package and integrity value. Ordinary setup uses `--frozen-lockfile`.
- pnpm applies a seven-day minimum release age to new resolutions. An urgent security update requires a reviewed, narrowly documented exception.
- Dependency lifecycle scripts are denied unless named in `allowBuilds`. The JavaScript graph permits only `esbuild`, whose pinned native executable is required by Vite. Rust build dependencies are forbidden for all four M1.4 product crates; transitive crate build scripts remain fixed and reviewed through `Cargo.lock`.
- Container references include both a readable version tag and a full immutable manifest digest. Floating tags such as `latest` are prohibited.
- License expressions must provide at least one complete choice from the approved allowlist. Every conjunct and exception in the selected SPDX branch must be approved; automated results are not legal advice.
- Cargo's historical `MIT/Apache-2.0` metadata spelling is interpreted as the same alternative choice as `MIT OR Apache-2.0`; it does not add either identifier to the allowlist.

## Dependency-license policy

The product owner approved the globally allowed SPDX identifiers in `tooling/pins.json`. The list includes [Blue Oak Model License 1.0.0](https://blueoakcouncil.org/license/1.0.0) as a permissive license, [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/) as a file-level copyleft license, and `Python-2.0`. Neither changes the repository's PolyForm Shield license. Any distribution that contains MPL-covered source or executable form must still satisfy the MPL's notice and source-availability conditions for those covered files.

The current BlueOak-licensed `minimatch`, MPL-licensed `lightningcss`, and Python-2.0-licensed `argparse@2.0.1` packages enter through development tooling. The product owner approved `Python-2.0` globally on 2026-09-04 after reviewing its use by the pinned OpenAPI generator's dependency graph; `argparse` is not Manager runtime code. M10.5 owns release-artifact notices, SBOM production, and final counsel review. Global approval means future dependencies using an allowed identifier pass the automated identifier check; reviewers must still evaluate dependency purpose, provenance, obligations, and artifact contents during updates. Cargo dependencies are held to the same identifier allowlist, crates.io provenance, and direct-upstream metadata checks.

## Update procedure

1. Read the primary release notes, compatibility policy, security advisories, and license metadata.
2. Confirm that the update belongs to the current work package and does not alter a prescribed technology or public/persisted/security boundary.
3. Update the owning manifest and every duplicate value asserted by `tooling/checks/manifest-pins.mjs`.
4. Regenerate the applicable lockfile or image digest from the reviewed source.
5. Inspect dependency and license changes, lifecycle scripts, provenance, and advisories.
6. Run `make check-versions`, `make lint`, `make test-unit`, `make check-license`, `make check-secrets`, and every other affected target.
7. Record any compatibility or operational change in the owning documentation; add an ADR when repository rules require one.

## Deferred selections

Local S3-compatible storage, provider SDKs and API versions, production base images, the worker runtime, and Codex CLI remain deferred to their owning packages. PostgreSQL 18.6 and SQLx 0.9.0 are selected by ADR-0006; later PostgreSQL minor and SQLx upgrades require clean/upgrade/RLS/TLS contract review. M1.5 must resolve the [archived MinIO OSS distribution](https://github.com/minio/minio) and its [outstanding security posture](https://github.com/minio/minio/security/advisories/GHSA-xh8f-g2qw-gcm7) before selecting a local object-storage image.
