# Toolchain and dependency version policy

Versions are reviewed implementation artifacts rather than timeless product policy. Every active tool, direct dependency, package manager, and container image is fixed in a machine-readable file and checked against `tooling/pins.json`.

## Active M1.2 pins

| Item            | Pin                                                                               | Authoritative file                           | Primary source                                                                             |
| --------------- | --------------------------------------------------------------------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------ |
| Rust            | 1.98.1, Cargo 1.98.1, Clippy 0.1.98, rustfmt 1.9.0-stable                         | `rust-toolchain.toml`                        | <https://blog.rust-lang.org/2026/09/03/Rust-1.98.1/>                                       |
| Node.js         | 24.20.0 LTS                                                                       | `.node-version`, `package.json`, `shell.nix` | <https://nodejs.org/en/blog/release/v24.20.0>                                              |
| pnpm            | 11.25.0 plus SHA-512 integrity                                                    | `package.json`, `pnpm-lock.yaml`             | <https://registry.npmjs.org/pnpm/11.25.0>                                                  |
| Nixpkgs         | `9387b3fcc0c23c86661636da63faabad4235a0a6`                                        | `shell.nix`                                  | <https://github.com/NixOS/nixpkgs/tree/9387b3fcc0c23c86661636da63faabad4235a0a6>           |
| Gitleaks        | 8.30.1 plus OCI digest                                                            | `Makefile`, `tooling/pins.json`              | <https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1>                                |
| PolyForm Shield | 1.0.0, SHA-256 `56328093d57c87dcf2811ddcc824caf2723a07ffc332e6fbe4f9f108a2893a91` | `LICENSE`, `tooling/pins.json`               | <https://github.com/polyformproject/polyform-licenses/blob/1.0.0/PolyForm-Shield-1.0.0.md> |

The exact SvelteKit, Svelte, adapter-node, Vite, TypeScript, ESLint, and Prettier dependency versions are declared in `package.json` and `manager-ui/package.json`, mirrored by `tooling/pins.json`, and resolved by `pnpm-lock.yaml`.

The M1.2 Rust libraries are exact-pinned in the workspace manifest, mirrored with their approved features, licenses, and upstream repositories in `tooling/pins.json`, and transitively fixed by `Cargo.lock`:

| Crate        | Version | Enabled features               | Purpose                                      |
| ------------ | ------- | ------------------------------ | -------------------------------------------- |
| `uuid`       | 1.26.0  | `std`, `v7`                    | UUIDv7 validation and process-local ordering |
| `time`       | 0.3.55  | `std`, `formatting`, `parsing` | Canonical RFC 3339 UTC timestamps            |
| `serde`      | 1.0.229 | `std`                          | Explicit primitive serialization contracts   |
| `thiserror`  | 2.0.20  | none                           | Layer-owned typed Rust errors                |
| `proptest`   | 1.11.0  | `std` (development only)       | Primitive property tests                     |
| `serde_json` | 1.0.151 | `std` (development only)       | Serialization contract tests                 |

All six direct Rust dependencies are `MIT OR Apache-2.0` and resolve from crates.io. Their upstream repositories are checked from Cargo metadata against `tooling/pins.json`.

## Resolution rules

- Direct dependency specifications must be one exact version. Ranges, dist-tags, and unpinned Git references fail repository checks.
- `pnpm-lock.yaml` fixes every transitive package and integrity value. Ordinary setup uses `--frozen-lockfile`.
- pnpm applies a seven-day minimum release age to new resolutions. An urgent security update requires a reviewed, narrowly documented exception.
- Dependency lifecycle scripts are denied unless named in `allowBuilds`. The JavaScript graph permits only `esbuild`, whose pinned native executable is required by Vite. Rust build dependencies are forbidden for the M1.2 product crates; transitive crate build scripts remain fixed and reviewed through `Cargo.lock`.
- Container references include both a readable version tag and a full immutable manifest digest. Floating tags such as `latest` are prohibited.
- License expressions must provide at least one complete choice from the approved allowlist. Every conjunct and exception in the selected SPDX branch must be approved; automated results are not legal advice.

## Dependency-license policy

The product owner approved the globally allowed SPDX identifiers in `tooling/pins.json`. The list includes [Blue Oak Model License 1.0.0](https://blueoakcouncil.org/license/1.0.0) as a permissive license and [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/) as a file-level copyleft license. Neither changes the repository's PolyForm Shield license. Any distribution that contains MPL-covered source or executable form must still satisfy the MPL's notice and source-availability conditions for those covered files.

The current BlueOak-licensed `minimatch` and MPL-licensed `lightningcss` packages enter through development tooling. M10.5 owns release-artifact notices, SBOM production, and final counsel review. Global approval means future dependencies using an allowed identifier pass the automated identifier check; reviewers must still evaluate dependency purpose, provenance, obligations, and artifact contents during updates. Cargo dependencies are held to the same identifier allowlist, crates.io provenance, and direct-upstream metadata checks.

## Update procedure

1. Read the primary release notes, compatibility policy, security advisories, and license metadata.
2. Confirm that the update belongs to the current work package and does not alter a prescribed technology or public/persisted/security boundary.
3. Update the owning manifest and every duplicate value asserted by `tooling/checks/manifest-pins.mjs`.
4. Regenerate the applicable lockfile or image digest from the reviewed source.
5. Inspect dependency and license changes, lifecycle scripts, provenance, and advisories.
6. Run `make check-versions`, `make lint`, `make test-unit`, `make check-license`, `make check-secrets`, and every other affected target.
7. Record any compatibility or operational change in the owning documentation; add an ADR when repository rules require one.

## Deferred selections

Axum and other API/runtime libraries, PostgreSQL/SQLx, local S3-compatible storage, provider SDKs and API versions, production base images, the worker runtime, and Codex CLI remain deferred to their owning packages. Their candidate versions must be revalidated and pinned when selected. In particular, M1.5 must resolve the [archived MinIO OSS distribution](https://github.com/minio/minio) and its [outstanding security posture](https://github.com/minio/minio/security/advisories/GHSA-xh8f-g2qw-gcm7) before selecting a local object-storage image; M1.2 does not silently choose an alternative prescribed technology.
