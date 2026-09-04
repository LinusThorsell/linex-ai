# Contributing

Read `AGENTS.md` and `spec.md` completely before planning or implementation. The specification is authoritative, accepted ADRs are binding beneath it, and work must stay inside the current package in `docs/implementation-plan.md`.

## Development workflow

1. Enter `nix-shell`; required host-level packages belong in the root `shell.nix`, not in undocumented global setup.
2. Run `make setup` to install exactly the committed pnpm lockfile.
3. Make the smallest change that satisfies the owning package.
4. Add tests at the lowest useful layer.
5. Run `make fmt`, `make lint`, `make test-unit`, and every other applicable top-level target.
6. Inspect the complete diff for scope, secret, generated-file, license, and dependency changes.

Do not weaken a normative requirement, modify `spec.md` or an accepted ADR, or change a security boundary, public API, persisted compatibility rule, prescribed technology, license decision, or later-package boundary without the required approval.

## Pins and generated files

- Direct dependencies use exact versions; transitive dependencies are fixed by committed lockfiles.
- Toolchain and image changes must update every representation verified by `tooling/checks/manifest-pins.mjs`.
- Never use floating container tags. Keep the readable tag and immutable manifest digest together.
- Regenerate lockfiles only as an explicit reviewed change. Use a frozen install for ordinary development.
- Rust HTTP DTOs/annotations are the editable API source. Run `make generate`; never hand-edit `openapi/manager-v1.json` or `manager-ui/src/lib/api/generated/`. `make generate-check` is the read-only drift check.
- Follow `docs/development/version-policy.md` for source, quarantine, and upgrade rules.

## Secrets and test data

Never commit credentials, tokens, private keys, production identifiers, customer data, or real provider payloads. Use only safe synthetic fixtures. `.env.example` lists the typed schema but leaves every secret value and secret-file path blank. PostgreSQL integration tests create uniquely named resources and may remove only resources created by that exact run.

Run `make check-secrets` before handoff. Do not add broad scanner allowlists to make a finding disappear.

## Licensing

Do not edit `LICENSE`, `NOTICE`, or the dependency-license allowlist without product-owner approval. `make check-license` verifies the official license checksum, required notice, and approved dependency-license policy. Automated scanning is not legal advice; qualified counsel review remains a release gate.
