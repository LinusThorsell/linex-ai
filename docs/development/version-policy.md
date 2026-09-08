# Toolchain and dependency version policy

Versions are reviewed implementation artifacts rather than timeless product policy. Every active tool, direct dependency, package manager, and container image is fixed in a machine-readable file and checked against `tooling/pins.json`.

## Active M2.5/M2R pins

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
| Docker Compose  | 5.4.0 plus platform SHA-256                                                       | `shell.nix`, `tooling/pins.json`             | <https://github.com/docker/compose/releases/tag/v5.4.0>                                                                                                               |
| Watchexec       | 2.5.1 plus platform SHA-256                                                       | Manager development Dockerfile, pins         | <https://github.com/watchexec/watchexec/releases/tag/v2.5.1>                                                                                                          |
| Actionlint      | 1.7.12 through pinned Nixpkgs derivation                                          | `shell.nix`, `tooling/pins.json`             | <https://github.com/rhysd/actionlint/releases/tag/v1.7.12>                                                                                                            |
| Chromium        | 152.0.7977.75 through pinned Nixpkgs derivation                                   | `shell.nix`, `tooling/pins.json`             | <https://www.chromium.org/>                                                                                                                                           |

M1.5 establishes these tag-and-manifest-digest-pinned OCI inputs; M2.1 reuses the Node image for its behavioral OAuth fake:

| Image                     | Exact tag        | Source and license                                                                           | M1.5 purpose                                                                              |
| ------------------------- | ---------------- | -------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| PostgreSQL official image | `18.6-trixie`    | [docker-library/postgres](https://github.com/docker-library/postgres), PostgreSQL License    | Local database/bootstrap and both database contract suites; exactly ADR-0006              |
| Rust official image       | `1.98.0-trixie`  | [rust-lang/docker-rust](https://github.com/rust-lang/docker-rust), MIT/Apache-2.0 repository | Installs the exact Rust 1.98.1 toolchain and Watchexec into the Manager development image |
| Node.js official image    | `24.20.0-trixie` | [nodejs/docker-node](https://github.com/nodejs/docker-node), MIT repository                  | Frozen UI dependencies, behavioral OAuth fake, and dependency-free SigV4 smoke client     |
| VersityGW                 | `v1.7.0`         | [versity/versitygw](https://github.com/versity/versitygw/releases/tag/v1.7.0), Apache-2.0    | Local/CI private S3-compatible service only, per ADR-0007                                 |
| WireMock                  | `3.13.2`         | [wiremock/wiremock](https://github.com/wiremock/wiremock/releases/tag/3.13.2), Apache-2.0    | Four availability-only fake-service identities                                            |
| Traefik                   | `v3.7.12`        | [traefik/traefik](https://github.com/traefik/traefik/releases/tag/v3.7.12), MIT              | Optional local file-provider routing parity                                               |
| Gitleaks                  | `v8.30.1`        | [gitleaks/gitleaks](https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1), MIT          | Existing working-tree/history secret scanning                                             |

The full manifest digests, upstream source, license, and purpose are centralized in `tooling/pins.json` and mechanically matched to Compose/Dockerfiles. Locally built `linex/*:m1.5`, `linex/*:m2.1`, `linex/*:m2.2`, and `linex/*:m2.3` images never stand alone as external provenance: every `FROM` is tag-and-digest pinned, and build inputs are the reviewed repository plus frozen Cargo/pnpm graphs. Docker Compose 5.4.0 and Chromium 152.0.7977.75 are supplied by the immutable Nixpkgs revision; version checks assert both derivations. Normal container startup never installs packages or resolves dependencies.

CI uses `actions/checkout` v6.0.2 at commit `de0fac2e4500dabe0009e67214ff5f5447ce83dd` and `cachix/install-nix-action` v31 at commit `13d8dd58da0234aa297dedd986986ccb8e7f3e24`. Both are MIT-licensed and recorded in `tooling/pins.json`. All workflow `uses:` values must be full 40-character commits; version comments are informational only.

The exact SvelteKit, Svelte, adapter-node, Vite, TypeScript, ESLint, Prettier, Playwright 1.62.0, and axe 4.13.0 dependency versions are declared in `package.json` and `manager-ui/package.json`, mirrored by `tooling/pins.json`, and resolved by `pnpm-lock.yaml`. ADR-0013 additionally pins shadcn-svelte 1.5.1, Tailwind CSS and its Vite plugin 4.3.3, Bits UI 2.19.0, Lucide Svelte 1.37.0, Inter variable 5.3.0, and the small checked-in component utility packages. The shadcn registry CLI is development-only; production assets are local and the reviewed registry source is committed. Playwright uses the Nixpkgs-pinned system Chromium and does not download an untracked browser binary.

The M1.4 Rust crates are exact-pinned in the workspace manifest, mirrored with their approved features, licenses, and upstream repositories in `tooling/pins.json`, and transitively fixed by `Cargo.lock`:

| Crate        | Version | Enabled features               | Purpose                                      |
| ------------ | ------- | ------------------------------ | -------------------------------------------- |
| `uuid`       | 1.26.0  | `std`, `v7`                    | UUIDv7 validation and process-local ordering |
| `time`       | 0.3.55  | `std`, `formatting`, `parsing` | Canonical RFC 3339 UTC timestamps            |
| `serde`      | 1.0.229 | `std`                          | Explicit primitive serialization contracts   |
| `thiserror`  | 2.0.20  | none                           | Layer-owned typed Rust errors                |
| `proptest`   | 1.11.0  | `std` (development only)       | Primitive property tests                     |
| `serde_json` | 1.0.151 | `std`                          | Canonical OpenAPI and serialization tests    |

The outer Manager, PostgreSQL adapter, and GitHub adapter use these dependencies. Identity normalization adds only `idna`, `unicode-casefold`, and `unicode-normalization` to `linex-domain`; `linex-application` remains transport/provider/persistence independent. Repository checks enforce Manager → adapters → application/domain and prohibit provider-to-provider or inner-to-outer imports.

| Crate                                      | Version | Enabled features                                                                       | Purpose                                                                        |
| ------------------------------------------ | ------: | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `axum`                                     |   0.8.9 | `http1`, `json`, `matched-path`, `query`, `tokio`                                      | HTTP router/server boundary and bounded list query extraction                  |
| `tokio`                                    |  1.53.1 | `macros`, `net`, `rt-multi-thread`, `signal`, `sync`, `time`                           | Manager runtime and graceful signals                                           |
| `tower`                                    |   0.5.3 | `util` (development only)                                                              | Router/service contract tests                                                  |
| `tower-http`                               |   0.7.1 | `sensitive-headers`                                                                    | Mark auth/cookie request and response headers sensitive                        |
| `tracing`                                  |  0.1.44 | `std`                                                                                  | Structured events                                                              |
| `tracing-subscriber`                       |  0.3.23 | `env-filter`, `fmt`, `json`, `registry`, `std`                                         | JSON stdout and allowlisted filtering                                          |
| `utoipa`                                   |   5.5.0 | `macros`                                                                               | Rust-owned OpenAPI annotations                                                 |
| `url`                                      |   2.5.8 | `std`                                                                                  | Typed URL validation                                                           |
| `ipnet`                                    |  2.12.1 | `std`                                                                                  | Canonical trusted-proxy CIDRs                                                  |
| `zeroize`                                  |   1.9.0 | `alloc`                                                                                | Zeroizing secret storage                                                       |
| `base64`                                   |  0.22.1 | `alloc`                                                                                | Canonical unpadded base64url protocol values                                   |
| `getrandom`                                |   0.4.3 | none                                                                                   | Operating-system cryptographic random bytes                                    |
| `sha2`                                     |  0.11.0 | none                                                                                   | Domain-separated hashes and PKCE S256                                          |
| `subtle`                                   |   2.6.1 | none                                                                                   | Constant-time CSRF proof comparison                                            |
| `reqwest`                                  |  0.13.4 | `form`, `rustls`                                                                       | Redirect-disabled bounded GitHub OAuth HTTP adapter                            |
| `idna`                                     |   1.1.0 | `alloc`, `compiled_data`                                                               | Deterministic internationalized email-domain normalization                     |
| `unicode-casefold`                         |   0.2.0 | none                                                                                   | Case-insensitive email local-part matching snapshot                            |
| `unicode-normalization`                    |  0.1.25 | none                                                                                   | NFC normalization for provider metadata and email                              |
| [`sqlx`](https://docs.rs/sqlx/0.9.0/sqlx/) |   0.9.0 | `migrate`, `postgres`, `runtime-tokio`, `time`, `tls-rustls-ring-native-roots`, `uuid` | PostgreSQL pool, migrations, typed values, and verified TLS inside the adapter |

`serde` and `serde_json` are also direct Manager and PostgreSQL-adapter dependencies. The adapter uses them only for typed, bounded safe audit state and privacy-preserving idempotent response replay; persistence DTOs do not enter the domain. `serde_json` is a normal Manager dependency because canonical OpenAPI emission occurs at runtime in the `openapi` command, while it remains development-only for the domain/application crates.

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

The product owner approved the globally allowed SPDX identifiers in `tooling/pins.json`. The list includes [Blue Oak Model License 1.0.0](https://blueoakcouncil.org/license/1.0.0) as a permissive license, [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/) as a file-level copyleft license, `Python-2.0`, [SIL Open Font License 1.1](https://openfontlicense.org/) for bundled fonts, and [Community Data License Agreement Permissive 2.0](https://spdx.org/licenses/CDLA-Permissive-2.0.html) for certificate data. None changes the repository's PolyForm Shield license. Any distribution that contains MPL-covered source or executable form must still satisfy the MPL's notice and source-availability conditions for those covered files. Font distributions must retain the OFL copyright and license notice and may not sell the font by itself.

The current BlueOak-licensed `minimatch`, MPL-licensed `lightningcss`, and Python-2.0-licensed `argparse@2.0.1` packages enter through development tooling. The product owner approved `Python-2.0` globally on 2026-09-04 after reviewing its use by the pinned OpenAPI generator's dependency graph; `argparse` is not Manager runtime code. The product owner approved `OFL-1.1` globally on 2026-09-06 so the Manager UI can bundle the pinned Inter font consistently across clients; M10.5 must retain the font's copyright and license notice in applicable distributions. The product owner approved `CDLA-Permissive-2.0` globally on 2026-09-06 after reviewing its use by `webpki-root-certs`, a target-specific transitive dependency of reqwest's production certificate-verification path. CDLA-Permissive-2.0 permits use, modification, and sharing of the data and places no restriction on results; sharing the data requires making the license text available. M10.5 must include that text in applicable release notices. The infrastructure-license allowlist contains `Apache-2.0`, `BSD-3-Clause`, `MIT`, `MIT OR Apache-2.0`, and `PostgreSQL` for recorded containers/tools/actions; the BSD entry covers pinned Chromium and was already approved for product dependencies. This does not broaden the product dependency allowlist. M10.5 owns release-artifact notices, SBOM production, and final counsel review. Global approval means future dependencies using an allowed identifier pass the automated identifier check; reviewers must still evaluate dependency purpose, provenance, obligations, and artifact contents during updates. Cargo dependencies are held to the same identifier allowlist, crates.io provenance, and direct-upstream metadata checks.

## Local S3 security decision

The MinIO Community Edition repository was archived and made read-only on 2026-04-25. Its final community release line is affected by [GHSA-xh8f-g2qw-gcm7 / CVE-2026-42600](https://github.com/minio/minio/security/advisories/GHSA-xh8f-g2qw-gcm7), a moderate authenticated path traversal in a distributed-cluster internode endpoint with no patched Community Edition release. The advisory explicitly says single-node standalone deployments do not register that route, so the contemplated M1.5 topology would not be affected. M1.5 nevertheless does not add MinIO server or client: the archived project has no maintained OSS patch line, and relying on topology as the only mitigation would be fragile if the stack changed.

ADR-0007 records product-owner approval to use VersityGW 1.7.0 for local and CI S3 protocol smoke only. Review covered the upstream release/tag, container labels/revision, Apache-2.0 license, configuration/health/credential documentation, immutable registry digest, and GitHub advisory database on 2026-09-04. The cited MinIO advisory affects MinIO's admin API implementation; VersityGW is an independent codebase and does not inherit that vulnerable handler. No published VersityGW GitHub Security Advisory affected v1.7.0 at review time.

Residual risk remains: VersityGW is younger, its public hardening/interop history is smaller than established S3 servers, an image digest does not prove every transitive component is vulnerability-free, and M1.5 uses plaintext HTTP inside a local internal network. Accordingly the image is not a production recommendation, has no host port, stores only synthetic development objects in one private bucket, receives generated local credentials through mounted files, and is exercised by signed upload/download/hash/delete plus anonymous-denial tests. Production S3 qualification remains a later explicit gate.

## Update procedure

1. Read the primary release notes, compatibility policy, security advisories, and license metadata.
2. Confirm that the update belongs to the current work package and does not alter a prescribed technology or public/persisted/security boundary.
3. Update the owning manifest and every duplicate value asserted by `tooling/checks/manifest-pins.mjs`.
4. Regenerate the applicable lockfile or image digest from the reviewed source.
5. Inspect dependency and license changes, lifecycle scripts, provenance, and advisories.
6. Run `make check-versions`, `make lint`, `make test-unit`, `make check-license`, `make check-secrets`, and every other affected target.
7. Record any compatibility or operational change in the owning documentation; add an ADR when repository rules require one.

## Deferred selections

Provider SDKs and API versions, the production S3 implementation/image and live qualification target, production application/base images, the worker runtime, and Codex CLI remain deferred to their owning packages. M1.5's VersityGW choice is strictly local/CI and establishes no production storage commitment. PostgreSQL 18.6 and SQLx 0.9.0 are selected by ADR-0006; later PostgreSQL minor and SQLx upgrades require clean/upgrade/RLS/TLS contract review.
