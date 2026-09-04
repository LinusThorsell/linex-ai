.DEFAULT_GOAL := help
.NOTPARALLEL:

PNPM := corepack pnpm
GITLEAKS_IMAGE := docker.io/zricethezav/gitleaks:v8.30.1@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f

.PHONY: help setup check-versions fmt fmt-check lint build-ui test test-unit check-license check-secrets check-targets generate generate-check dev stop test-integration test-e2e migrate compose-smoke test-walking-skeleton

help:
	@echo "M1.4 supported targets:"
	@echo "  setup          Fetch the pinned Cargo and pnpm dependency graphs"
	@echo "  check-versions Verify Rust, Node.js, and pnpm versions"
	@echo "  fmt            Format repository-owned files"
	@echo "  fmt-check      Check formatting without modifying files"
	@echo "  lint           Compile and lint Rust, manifests, boundaries, JS, TS, and SvelteKit"
	@echo "  build-ui       Build the route-less SvelteKit service shell"
	@echo "  generate       Regenerate canonical OpenAPI and the TypeScript Fetch client"
	@echo "  generate-check Verify generated artifacts without rewriting them"
	@echo "  test-unit      Run Rust unit/property/doc tests and repository policy tests"
	@echo "  test-integration Run the pinned isolated PostgreSQL contract suite"
	@echo "  migrate        Apply and verify explicit PostgreSQL migrations"
	@echo "  check-license  Verify project and dependency licenses"
	@echo "  check-secrets  Scan Git history and the working tree with pinned Gitleaks"
	@echo "  test           Run every meaningful M1.4 check"
	@echo "Future targets exist but fail with their owning work package."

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
	node tooling/checks/manifest-pins.mjs
	node tooling/checks/structure.mjs
	node tooling/checks/rust-boundaries.mjs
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
	$(MAKE) --no-print-directory check-license
	$(MAKE) --no-print-directory check-secrets
	$(MAKE) --no-print-directory check-targets

dev:
	node tooling/deferred-target.mjs dev M1.5 "the local Compose development stack"

stop:
	node tooling/deferred-target.mjs stop M1.5 "the local Compose development stack"

test-integration:
	node tests/integration/postgres.mjs

test-e2e:
	node tooling/deferred-target.mjs test-e2e M1.5 "the Compose-backed end-to-end harness"

generate:
	node tooling/generate.mjs --write

generate-check:
	node tooling/generate.mjs --check

migrate:
	cargo run --locked -p linex-manager -- migrate

compose-smoke:
	node tooling/deferred-target.mjs compose-smoke M1.5 "the pinned local Compose stack"

test-walking-skeleton:
	node tooling/deferred-target.mjs test-walking-skeleton M4.7 "the fake-backed production-path walking skeleton"
