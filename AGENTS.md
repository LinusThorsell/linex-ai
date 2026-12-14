# Repository instructions

## Authority and scope

- Before the first planning or implementation action in a logical task, read `spec.md` completely. It is the authoritative product and architecture specification. If it was already read in the current task and has not changed, do not reread it. Reread the applicable sections when scope changes, and reread the whole file if `spec.md` changes.
- Do not modify `spec.md`, weaken a normative requirement, broaden permissions, expose a new credential class, make data public, or change a role/workflow without explicit product-owner approval.
- Apply the conflict precedence in spec section 1: isolation/authorization, deterministic verification, preservation/auditability, product behavior, then convenience. Surface conflicts; never silently reinterpret them.
- Implement only v1 scope. Preserve the extension points in section 30, but do not partially implement future features.
- Prefer the smallest compliant design. Add an ADR under `docs/adr/` before introducing or changing an architectural decision that materially affects a security boundary, persisted compatibility, provider permissions, public API, worker isolation, or an approved technology. A fix that implements an existing specification or accepted ADR does not require a new ADR. Supersede accepted decisions with a new ADR; do not silently rewrite them.

## Architectural boundaries

- Keep the Rust Manager a modular monolith and the UI an independently deployable SvelteKit service with no database access.
- Keep domain code independent of transports, persistence, provider SDKs, and provider payload shapes. Access Plane, GitHub, Hetzner, Codex, and S3 only through explicit ports/adapters.
- Keep business rules, authorization decisions, validation, lifecycle policy, state transitions, idempotency semantics, cleanup policy, and orchestration in Rust domain/application code. PostgreSQL is not an application service layer.
- Persistence adapters may use explicit parameterized SQL, transactions, row/advisory locks, compare-and-swap writes, bounded cleanup statements, and PostgreSQL-observed time. Production Rust MUST NOT call user-defined PostgreSQL functions or procedures. Do not add stored business routines or business triggers.
- The only permitted user-defined database routines are explicitly allowlisted, side-effect-free helpers used exclusively inside RLS policies. Prefer `SECURITY INVOKER`; any `SECURITY DEFINER` helper needs documented necessity, a fixed safe search path, least-privilege execution, and adversarial tests. Any broader exception requires an owner-approved superseding ADR.
- PostgreSQL is authoritative for structured state, queues, leases, sessions, revisions, events, and outboxes; object storage is authoritative for blobs. Correctness must not rely on process memory, local replica files, sticky sessions, or `LISTEN/NOTIFY`.
- Every tenant operation must carry an explicit organization context and enforce both server-side RBAC and database RLS. Cross-tenant administration uses a separate, audited platform-admin path.
- Treat repositories, provider content, dependencies, applications under test, and all agent output as untrusted. Keep the trusted Supervisor/control plane small, and never expose platform or cross-tenant credentials to the agent boundary.
- Authoritative transitions and provider effects must be deterministic, transactional where specified, idempotent, fenced, and independently verified. Never promote an AI claim directly into authoritative state.
- Preserve immutable history and user work. Corrections append records and retries create executions. Treat migrations belonging to completed or deployed milestones as immutable. M2R.3 is complete and migrations 1–8 are permanently frozen; the ADR-0016 rewrite exception has ended. Every later SQL correction requires a new forward migration numbered 9 or later. Compatibility with the abandoned pre-M2R checksums/schema remains unsupported. State explicitly whether a handoff changes SQL and which new migration applies.
- Treat accepted ADRs as binding technical constraints beneath `spec.md`. In particular, execution persistence follows `docs/adr/0001-execution-persistence.md`, and worker authorization follows `docs/adr/0002-worker-identity-and-execution-capabilities.md`.
- Treat M2R as a hard development gate. Do not begin or merge Milestone 3 or later implementation until every M2R package and its parity/isolation checks pass. M2.6 is intentionally skipped; follow the redistributed ownership in `docs/implementation-plan.md`.
- M2R removed every legacy application-callable routine, business trigger, and Rust routine caller. The historical delete-only policy is not permission to restore consumed debt; the independent final-state and migration-freeze checks remain authoritative.

## Working rules

- Make repository changes in a dedicated Git worktree for each task. Keep edits, staging, and commits in that worktree so concurrent agents can work in their own checkouts.
- Keep changes reviewable and aligned with `docs/implementation-plan.md`; update `docs/requirements-traceability.md` when requirements, implementation areas, or verification change.
- Do not commit real credentials, tokens, raw secret values, private keys, or production data. Logs, fixtures, errors, and audits must use safe synthetic data and avoid secret/source leakage.
- Use UUIDv7 for internal IDs and timezone-aware UTC for persisted timestamps.
- Use pinned toolchains/dependencies, Rust Edition 2024, strict TypeScript, Svelte 5 runes, `pnpm`, explicit SQL migrations, and reproducible generated files.
- This repository is developed on NixOS. Declare every host-level package required by repository workflows in the root `shell.nix`; do not rely on ad hoc global installation. Run repository workflows through the root Nix shell, for example `nix-shell --run 'make lint'`, unless already inside that shell. Do not treat a host tool missing outside the declared shell as a repository defect.
- When editing Svelte, follow the repository-required Svelte code-writer and best-practices guidance; use the shadcn workflow for shadcn-svelte components. Run the required Svelte autofixer for every changed component and resolve all diagnostics before the top-level checks.
- When resolving review findings, track each finding to its implementation, regression test, and relevant verification target. Do not report the review as resolved while any finding lacks one of those three forms of evidence.

## Data and asynchronous correctness

- Before tenant- or route-scoped asynchronous UI work, capture the organization ID and a route generation. After every `await`, verify that both remain current before mutating state, showing feedback, or navigating. Add delayed-response switch tests for reads and mutations.
- Never append a newly created record to an incomplete keyset page. Invalidate and reload the page, or use a merge that preserves the cursor boundary and deduplicates by stable ID.
- Treat display names as non-unique. Selection controls and accessible names must include a non-secret stable discriminator.
- Public API handlers must map framework extractor failures into the stable `ApiError` envelope. Invalid identifier paths retain non-enumerating behavior.
- Idempotency fingerprints must include every normalized input that changes the effect or its audit meaning. Exact expired-key replacement must occur under the per-key lock and must not depend on bounded backlog cleanup.

## Verification

- Every behavior change requires tests at the lowest useful layer plus the relevant isolation, contract, integration, security, or accessibility coverage from spec section 25.
- Always run the narrowest affected tests, `make fmt`, `make lint`, and `git diff --check` before handing off.
- For Rust behavior changes, run `make test-unit`.
- For SQL, grants, constraints, or RLS changes, run `make test-integration`, including clean and upgrade migrations, runtime-role RLS behavior, constraints, and relevant query plans. Also run `make compose-smoke` when migration or startup compatibility is affected.
- For database-boundary changes, also prove that production Rust contains no calls to user-defined PostgreSQL routines, the schema contains no business trigger/routine, and every remaining RLS-only helper exactly matches the ADR-0016 allowlist and safety attributes.
- For Svelte critical paths, run the required Svelte autofixer for every changed component and `make test-e2e`; retain automated accessibility and keyboard coverage.
- For OpenAPI or generated-client inputs, run `make generate`, review the generated changes, and then run `make generate-check`.
- For dependency, workflow, image, or supply-chain changes, run the corresponding `make check-versions`, `make check-license`, `make check-targets`, `make check-secrets`, and `make compose-smoke-failure` checks as applicable.
- Provider changes require fake-backed contract tests; live-provider tests remain explicit and optional. Security-boundary changes require negative/adversarial tests.
- Keep `make test-walking-skeleton` exercising the real application/state/queue/outbox/provider-port path. Fakes must not bypass production authorization or persistence boundaries and must be rejected by production configuration.
- If a required check cannot run, report exactly what was not run and why. Do not mark a milestone or work package complete with failing checks, exposed placeholders, or unverified acceptance criteria.

### CI job sizing

- Aim for each hosted CI job to finish in under ten minutes, including runner setup, builds, and tests. When adding coverage or investigating a slow job, check hosted step timings and logs. Split independent checks into parallel jobs or rebalance existing shards when a job is likely to exceed that target.
- Keep job and subprocess deadlines bounded. Give each PostgreSQL shard its own disposable database and each Playwright shard its own Compose stack so failures stay isolated and fixtures do not depend on execution order across jobs.
- Keep the full local Make targets and all required coverage. When changing a matrix, verify that every PostgreSQL contract and Playwright case is assigned exactly once, update the affected workflow policy checks, and record the shard assignments and local commands in the [CI test inventory](docs/development/ci-test-inventory.md).

## Provider development and review learnings

- Start provider work at `crates/application/src/ports/providers/` and `docs/development/provider-contracts.md`. Reusable async suites and fixture interfaces live in `tests/contract/providers/`; their normal-CI entry point is `crates/application/tests/provider_contracts.rs` through `make test-unit`.
- Keep behavioral fixture controls in test support. They have no production selector or library export. Compose's four provider health stubs remain availability-only, and GitHub OAuth has its own separate behavioral fixture and contracts.
- Have each adapter supply its own fixture factory and independent expected values. External IDs, versions, heads, ordering and deduplication behavior must not be hardcoded to one fake. `suites::run` supports immediately-ready fakes only; await the async suites on the adapter's runtime for network/process fixtures.
- Exercise providers without native idempotency as well as reconciled effects. Repeated Linex effect identity can produce distinct provider identities when deduplication is not guaranteed. Qualify an uncertain effect through an independent observation; do not repeat a create or invocation merely to discover whether it succeeded.
- Keep tenant authority, connection/resource routing, platform compute authority and future worker execution capabilities distinct. A matching routing ID is never sufficient authorization. Agent claims remain advisory, and missing version/ordering information remains explicitly unknown.
- Update exact dependency pins and Cargo metadata expectations for changed dependency edges, including dev-only kinds; an already-pinned package still needs its new crate/kind recorded.
- Review untracked files as well as `git diff`: new provider modules and shared test support may be untracked during a handoff. Run `git status --short` and `git ls-files --others --exclude-standard` before deciding what the review covers.
