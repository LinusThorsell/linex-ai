# Contributing

Read `AGENTS.md` and `spec.md` completely before planning or implementation. The specification is authoritative, accepted ADRs are binding beneath it, and work must stay inside the current package in `docs/implementation-plan.md`.

## Development workflow

1. Enter `nix-shell`; required host-level packages belong in the root `shell.nix`, not in undocumented global setup.
2. Run `make setup` to install exactly the committed pnpm and Cargo graphs.
3. Use `make dev` for the fixed `linex-dev` local project; use `make stop` to preserve data and the explicitly confirmed `make reset-local` only when that project's data may be deleted.
4. Make the smallest change that satisfies the owning package.
5. Add tests at the lowest useful layer.
6. Run `make fmt`, `make lint`, `make test-unit`, and every other applicable top-level target.
7. Inspect the complete diff for scope, secret, generated-file, license, and dependency changes.

Do not weaken a normative requirement, modify `spec.md` or an accepted ADR, or change a security boundary, public API, persisted compatibility rule, prescribed technology, license decision, or later-package boundary without the required approval.

## Pins and generated files

- Direct dependencies use exact versions; transitive dependencies are fixed by committed lockfiles.
- Toolchain, OCI image, development-tool, and GitHub Action changes must update the immutable version/digest/commit, source, license, and purpose representations verified by repository policy.
- Never use floating container tags. Keep the readable tag and immutable manifest digest together.
- Regenerate lockfiles only as an explicit reviewed change. Use a frozen install for ordinary development.
- Rust HTTP DTOs/annotations are the editable API source. Run `make generate`; never hand-edit `openapi/manager-v1.json` or `manager-ui/src/lib/api/generated/`. `make generate-check` is the read-only drift check.
- Follow `docs/development/version-policy.md` for source, quarantine, and upgrade rules.

## Secrets and test data

Never commit credentials, tokens, private keys, production identifiers, customer data, or real provider payloads. Use only safe synthetic fixtures. `.env.example` lists the typed schema but leaves every secret value and secret-file path blank. Local Compose credentials are generated under ignored `.local/compose/secrets/`, are never production examples, and must not be copied into logs or fixtures. PostgreSQL and Compose integration tests create uniquely named resources and may remove only resources created by that exact run; Docker-wide prune commands and broad volume deletion are prohibited.

Run `make check-secrets` before handoff. Do not add broad scanner allowlists to make a finding disappear. Compose and workflow changes must pass the negative policy fixtures for pinned images/actions, loopback ports, least privilege, no Docker socket/host networking, private object storage, credential separation, and fork-safe CI.

The secret-scan target first runs the pinned scanner against synthetic regression fixtures, then scans Git history and the working tree. The specification's credential milestone summary has an exact-content, path- and rule-scoped exception that survives line-number changes. The fixtures prove that credentials beside that prose still fail scanning.

## Licensing

Do not edit `LICENSE`, `NOTICE`, or the dependency-license allowlist without product-owner approval. `make check-license` verifies the official license checksum, required notice, and approved dependency-license policy. Automated scanning is not legal advice; qualified counsel review remains a release gate.
