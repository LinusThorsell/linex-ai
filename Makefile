.DEFAULT_GOAL := help
.NOTPARALLEL:

PNPM := corepack pnpm
GITLEAKS_IMAGE := docker.io/zricethezav/gitleaks:v8.30.1@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f

.PHONY: help setup check-versions fmt fmt-check lint build-ui test test-unit check-license check-secrets check-targets generate generate-check dev stop reset-local test-integration test-e2e migrate compose-smoke compose-smoke-failure test-walking-skeleton

help:
	@echo "Linex repository targets:"
	@echo "  setup          Fetch the pinned Cargo and pnpm dependency graphs"
	@echo "  check-versions Verify Rust, Node.js, pnpm, Compose, Actionlint, and Chromium versions"
	@echo "  fmt            Format repository-owned files"
	@echo "  fmt-check      Check formatting without modifying files"
	@echo "  lint           Compile and lint Rust, manifests, boundaries, JS, TS, and SvelteKit"
	@echo "  build-ui       Build the SvelteKit identity, organization, and admin UI"
	@echo "  generate       Regenerate canonical OpenAPI and the TypeScript Fetch client"
	@echo "  generate-check Verify generated artifacts without rewriting them"
	@echo "  test-unit      Run Rust unit/property/doc tests and repository policy tests"
	@echo "  test-integration Run the pinned isolated PostgreSQL contract suite"
	@echo "  test-walking-skeleton Run the credential-free Manager workflow against PostgreSQL"
	@echo "  dev            Build, start, and wait for the loopback-only local stack"
	@echo "  stop           Stop the local stack while preserving its data"
	@echo "  reset-local    Remove only linex-dev data after an explicit confirmation"
	@echo "  compose-smoke  Run the isolated Compose security and lifecycle contract"
	@echo "  compose-smoke-failure Prove bounded failure diagnostics, canary detection, and cleanup"
	@echo "  test-e2e       Run the browser-level identity, tenancy, and accessibility slice"
	@echo "  migrate        Apply and verify explicit PostgreSQL migrations"
	@echo "  check-license  Verify project and dependency licenses"
	@echo "  check-secrets  Scan Git history and the working tree with pinned Gitleaks"
	@echo "  test           Run the repository verification targets"

setup:
	corepack install --global "$$(node -p 'require("./package.json").packageManager')"
	$(PNPM) install --frozen-lockfile
	cargo fetch --locked

check-versions:
	node tooling/checks/versions.mjs

fmt:
	$(PNPM) run format
	nixfmt shell.nix
	cargo fmt --all

fmt-check:
	$(PNPM) run format:check
	nixfmt --check shell.nix
	cargo fmt --all --check

lint:
	actionlint .github/workflows/ci.yml
	node tooling/checks/manifest-pins.mjs
	node tooling/checks/compose-policy.mjs
	node tooling/checks/workflow-policy.mjs
	node tooling/checks/structure.mjs
	node tooling/checks/rust-boundaries.mjs
	node tooling/checks/migration-freeze.mjs
	node tooling/checks/m2r-handoff.mjs
	node tooling/checks/postgres-boundary.mjs
	cargo check --workspace --all-targets --locked
	cargo clippy --workspace --all-targets --locked -- -D warnings
	$(PNPM) run lint
	$(PNPM) run check:ui

build-ui:
	$(PNPM) run build:ui

test-unit:
	cargo test --workspace --lib --tests --locked
	cargo test --workspace --doc --locked
	$(PNPM) run test:unit

check-license:
	node tooling/checks/license.mjs
	node tooling/checks/dependency-licenses.mjs

check-secrets:
	node --test tests/security/gitleaks.test.mjs
	docker run --rm --volume "$(CURDIR):/repo:ro" $(GITLEAKS_IMAGE) git --config /repo/.gitleaks.toml --gitleaks-ignore-path /repo/.gitleaksignore --no-banner --redact=100 /repo
	docker run --rm --volume "$(CURDIR):/repo:ro" $(GITLEAKS_IMAGE) dir --config /repo/.gitleaks.toml --gitleaks-ignore-path /repo/.gitleaksignore --no-banner --redact=100 /repo

check-targets:
	node tooling/checks/make-targets.mjs

test:
	$(MAKE) --no-print-directory check-versions
	$(MAKE) --no-print-directory fmt-check
	$(MAKE) --no-print-directory lint
	$(MAKE) --no-print-directory generate-check
	$(MAKE) --no-print-directory build-ui
	$(MAKE) --no-print-directory test-unit
	$(MAKE) --no-print-directory test-integration
	$(MAKE) --no-print-directory test-walking-skeleton
	$(MAKE) --no-print-directory test-e2e
	$(MAKE) --no-print-directory compose-smoke
	$(MAKE) --no-print-directory compose-smoke-failure
	$(MAKE) --no-print-directory check-license
	$(MAKE) --no-print-directory check-secrets
	$(MAKE) --no-print-directory check-targets

dev:
	node tooling/local-stack.mjs dev

stop:
	node tooling/local-stack.mjs stop

reset-local:
	node tooling/local-stack.mjs reset

test-integration:
	node tests/integration/postgres.mjs

test-e2e:
	node tests/e2e/local-stack.mjs

generate:
	node tooling/generate.mjs --write

generate-check:
	node tooling/generate.mjs --check

migrate:
	cargo run --locked -p linex-manager -- migrate

compose-smoke:
	node tests/compose/harness.mjs

compose-smoke-failure:
	node tests/compose/failure-contract.mjs

test-walking-skeleton:
	node tests/integration/postgres.mjs --walking-skeleton
