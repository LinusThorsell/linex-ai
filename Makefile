.DEFAULT_GOAL := help
.NOTPARALLEL:

PNPM := corepack pnpm
GITLEAKS_IMAGE := docker.io/zricethezav/gitleaks:v8.30.1@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f

.PHONY: help setup check-versions fmt fmt-check lint build-ui test test-unit check-license check-secrets check-targets dev stop test-integration test-e2e generate migrate compose-smoke test-walking-skeleton

help:
	@echo "M1.1 supported targets:"
	@echo "  setup          Install the pinned pnpm dependency graph"
	@echo "  check-versions Verify Rust, Node.js, and pnpm versions"
	@echo "  fmt            Format repository-owned files"
	@echo "  fmt-check      Check formatting without modifying files"
	@echo "  lint           Check manifests, boundaries, JavaScript, TypeScript, and SvelteKit"
	@echo "  build-ui       Build the route-less SvelteKit service shell"
	@echo "  test-unit      Run M1.1 repository policy tests"
	@echo "  check-license  Verify project and dependency licenses"
	@echo "  check-secrets  Scan Git history and the working tree with pinned Gitleaks"
	@echo "  test           Run every meaningful M1.1 check"
	@echo "Future targets exist but fail with their owning work package."

setup:
	corepack install --global "$$(node -p 'require("./package.json").packageManager')"
	$(PNPM) install --frozen-lockfile

check-versions:
	node tooling/checks/versions.mjs

fmt:
	$(PNPM) run format
	nixfmt shell.nix
	@echo "Rust formatting deferred: the M1.1 Cargo workspace has no product members."

fmt-check:
	$(PNPM) run format:check
	nixfmt --check shell.nix
	@echo "Rust formatting check deferred: the M1.1 Cargo workspace has no product members."

lint:
	node tooling/checks/manifest-pins.mjs
	node tooling/checks/structure.mjs
	cargo metadata --locked --no-deps --format-version 1 >/dev/null
	$(PNPM) run lint
	$(PNPM) run check:ui

build-ui:
	$(PNPM) run build:ui

test-unit:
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
	$(MAKE) --no-print-directory build-ui
	$(MAKE) --no-print-directory test-unit
	$(MAKE) --no-print-directory check-license
	$(MAKE) --no-print-directory check-secrets
	$(MAKE) --no-print-directory check-targets

dev:
	node tooling/deferred-target.mjs dev M1.5 "the local Compose development stack"

stop:
	node tooling/deferred-target.mjs stop M1.5 "the local Compose development stack"

test-integration:
	node tooling/deferred-target.mjs test-integration M1.4 "the first persistence-backed integration suite"

test-e2e:
	node tooling/deferred-target.mjs test-e2e M1.5 "the Compose-backed end-to-end harness"

generate:
	node tooling/deferred-target.mjs generate M1.3 "OpenAPI and TypeScript client generation"

migrate:
	node tooling/deferred-target.mjs migrate M1.4 "explicit PostgreSQL migrations"

compose-smoke:
	node tooling/deferred-target.mjs compose-smoke M1.5 "the pinned local Compose stack"

test-walking-skeleton:
	node tooling/deferred-target.mjs test-walking-skeleton M4.7 "the fake-backed production-path walking skeleton"
