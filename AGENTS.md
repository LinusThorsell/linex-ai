# Repository instructions

## Authority and scope

- Read `spec.md` completely before planning or implementation work. It is the authoritative product and architecture specification.
- Do not modify `spec.md`, weaken a normative requirement, broaden permissions, expose a new credential class, make data public, or change a role/workflow without explicit product-owner approval.
- Apply the conflict precedence in spec section 1: isolation/authorization, deterministic verification, preservation/auditability, product behavior, then convenience. Surface conflicts; never silently reinterpret them.
- Implement only v1 scope. Preserve the extension points in section 30, but do not partially implement future features.
- Prefer the smallest compliant design. Before a choice materially affects a security boundary, persisted compatibility, provider permissions, public API, worker isolation, or an approved technology, add an ADR under `docs/adr/`.

## Architectural boundaries

- Keep the Rust Manager a modular monolith and the UI an independently deployable SvelteKit service with no database access.
- Keep domain code independent of transports, persistence, provider SDKs, and provider payload shapes. Access Plane, GitHub, Hetzner, Codex, and S3 only through explicit ports/adapters.
- PostgreSQL is authoritative for structured state, queues, leases, sessions, revisions, events, and outboxes; object storage is authoritative for blobs. Correctness must not rely on process memory, local replica files, sticky sessions, or `LISTEN/NOTIFY`.
- Every tenant operation must carry an explicit organization context and enforce both server-side RBAC and database RLS. Cross-tenant administration uses a separate, audited platform-admin path.
- Treat repositories, provider content, dependencies, applications under test, and all agent output as untrusted. Keep the trusted Supervisor/control plane small, and never expose platform or cross-tenant credentials to the agent boundary.
- Authoritative transitions and provider effects must be deterministic, transactional where specified, idempotent, fenced, and independently verified. Never promote an AI claim directly into authoritative state.
- Preserve immutable history and user work. Corrections append records; retries create executions; migrations are explicit and forward-only in production.
- Treat accepted ADRs as binding technical constraints beneath `spec.md`. In particular, execution persistence follows `docs/adr/0001-execution-persistence.md`, and worker authorization follows `docs/adr/0002-worker-identity-and-execution-capabilities.md`.

## Working rules

- Keep changes reviewable and aligned with `docs/implementation-plan.md`; update `docs/requirements-traceability.md` when requirements, implementation areas, or verification change.
- Do not commit real credentials, tokens, raw secret values, private keys, or production data. Logs, fixtures, errors, and audits must use safe synthetic data and avoid secret/source leakage.
- Use UUIDv7 for internal IDs and timezone-aware UTC for persisted timestamps.
- Use pinned toolchains/dependencies, Rust Edition 2024, strict TypeScript, Svelte 5 runes, `pnpm`, explicit SQL migrations, and reproducible generated files.
- This repository is developed on NixOS. Declare every host-level package required by repository workflows in the root `shell.nix`; do not rely on ad hoc global installation.
- When editing Svelte, follow the repository-required Svelte code-writer and best-practices guidance; use the shadcn workflow for shadcn-svelte components.

## Verification

- Every behavior change requires tests at the lowest useful layer plus the relevant isolation, contract, integration, security, or accessibility coverage from spec section 25.
- Before handing off, run the narrowest affected checks, then the applicable top-level targets: `make fmt`, `make lint`, `make test-unit`, `make test-integration`, `make test-e2e`, `make generate`, and/or `make compose-smoke`.
- Changes to SQL must verify clean and upgrade migrations, runtime-role RLS behavior, constraints, and relevant query plans. Changes to OpenAPI or generated clients must pass drift checks.
- Provider changes require fake-backed contract tests; live-provider tests remain explicit and optional. Security-boundary changes require negative/adversarial tests. UI critical paths require automated accessibility and keyboard checks.
- Keep `make test-walking-skeleton` exercising the real application/state/queue/outbox/provider-port path. Fakes must not bypass production authorization or persistence boundaries and must be rejected by production configuration.
- If a required check cannot run, report exactly what was not run and why. Do not mark a milestone or work package complete with failing checks, exposed placeholders, or unverified acceptance criteria.
