# Architecture decision records

ADRs capture technical choices that affect security boundaries, persisted compatibility, provider permissions, public protocols, worker isolation, or prescribed technologies. `spec.md` remains authoritative; an ADR may clarify implementation semantics but may not weaken or silently reinterpret a normative requirement.

## Decision index

| ADR                                                                               | Status                  | Decision                                                                                                               | Owning packages                         |
| --------------------------------------------------------------------------------- | ----------------------- | ---------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| [ADR-0001](0001-execution-persistence.md)                                         | Accepted                | Immutable execution definition and facts with a fenced mutable runtime projection                                      | M4.1, M4.3–M4.4, M7.1, M7.6             |
| [ADR-0002](0002-worker-identity-and-execution-capabilities.md)                    | Accepted                | Separate generation transport identity from short-lived execution authorization                                        | M5.3, M6.2, M6.4–M6.6, M7.4–M7.5        |
| [ADR-0003](0003-layered-rust-boundaries-and-domain-primitives.md)                 | Accepted                | Layer-owned Rust errors and explicit domain/application boundaries                                                     | M1.2                                    |
| [ADR-0004](0004-public-api-versioning-and-generation.md)                          | Accepted                | Versioned public API, safe HTTP errors, and deterministic OpenAPI/client generation                                    | M1.3, M4.6                              |
| [ADR-0005](0005-deployment-input-and-forwarded-metadata-trust.md)                 | Accepted                | Fail-closed production transport, secret-file, cookie, and proxy trust semantics                                       | M1.3, M1.4, M2.2                        |
| [ADR-0006](0006-postgresql-ownership-migrations-and-rls.md)                       | Accepted                | Separate PostgreSQL ownership, explicit migrations, compatibility checks, and transaction-local RLS context            | M1.4, M2.1, M2.3–M2.5, M2R, M9.6b–M9.6c |
| [ADR-0007](0007-local-s3-development-service.md)                                  | Accepted                | Replace archived MinIO Community Edition with VersityGW for local/CI private S3 protocol smoke only                    | M1.5, M3.1, M7.5, M9.6b                 |
| [ADR-0008](0008-github-oauth-identity-and-minimum-session.md)                     | Accepted                | GitHub OAuth identity with separate credentials and a minimum final-format server-side session                         | M2.1–M2.3                               |
| [ADR-0009](0009-m2-1-oauth-review-remediation.md)                                 | Accepted                | Atomic OAuth-to-session handoff and bounded M2.1 review remediation                                                    | M2.1–M2.2, M2R                          |
| [ADR-0010](0010-server-session-lifecycle-csrf-and-browser-security.md)            | Accepted                | PostgreSQL-authoritative renewal/invalidation, synchronizer CSRF, host-only cookies, and browser headers               | M2.2–M2.5, M2R                          |
| [ADR-0011](0011-m2-2-independent-review-remediation.md)                           | Accepted                | Replacement-safe revocation, retained rotation lineage, exact UI CSP/cache policy, and API contract fixes              | M2.2–M2.3, M2R                          |
| [ADR-0012](0012-m2-3-organization-membership-administration.md)                   | Accepted                | Tenant membership, minimum final-format audit/RLS, and immutable numeric platform administration                       | M2.3–M2.5, M2R, M9.4, M9.6a             |
| [ADR-0013](0013-manager-ui-shadcn-svelte-design-system.md)                        | Accepted                | Repository-wide Manager UI composition with shadcn-svelte, semantic tokens, and local assets                           | M2.1–M10.5                              |
| [ADR-0014](0014-project-roles-and-authorization-kernel.md)                        | Accepted                | Membership-bound project roles with sealed, current, capability-specific authorization                                 | M2.4, M2R, M3–M8                        |
| [ADR-0015](0015-tenant-rls-safe-projections.md)                                   | Accepted                | Forced tenant RLS, separated repositories, safe projections, and future resource/job authorization seams               | M2.5, M2R, M4.4, M4.6, M7.5             |
| [ADR-0016](0016-rust-owned-business-logic-and-predeployment-migration-rewrite.md) | Accepted                | Rust-owned business logic, RLS-only database helpers, M2R gate, and reset-required unreleased migration rewrite        | M2R.1–M2R.3, M3–M10                     |
| [ADR-0017](0017-plane-connections-and-encryption-prerequisite.md)                 | Implementation decision | Plane connections, fenced checks, shared limiting, and the reusable AEAD prerequisite                                  | M3.2, M5.1                              |
| [ADR-0018](0018-github-app-installation-connections.md)                           | Implementation decision | Separate App ownership verification, selected repository discovery, scoped tokens and lifecycle invalidation           | M3.3                                    |
| [ADR-0019](0019-project-mappings-and-logical-lifecycle.md)                        | Implementation decision | Scoped project selections, Rust lifecycle, deletion/recovery fences and later cancellation/grant contracts             | M3.4                                    |
| [ADR-0020](0020-immutable-project-settings.md)                                    | Implementation decision | Immutable normalized settings/default/mapping snapshots, conditional edits, bounded syntax parsing and task-pin policy | M3.5, M4.1, M5.4                        |

| [ADR-0021](0021-project-setup-readiness-and-webhook-verification.md) | Implementation decision; webhook boundary owner-approved | Version-bound setup, independently observed provider facts, write-only per-project webhook secrets and explicit 503 until durable ingestion | M3.6, M4.2 |

ADR-0016 partially supersedes the database-implementation mechanisms in
ADR-0006, ADR-0009, ADR-0010, ADR-0011, ADR-0012, ADR-0014, and ADR-0015. Their
product, security, concurrency, audit, and public-contract outcomes remain
binding; their application-callable stored-routine, business-trigger, and
immutable unreleased-migration mechanisms do not.

Use [the template](template.md) for new decisions. Create an ADR before implementation when the gate in `AGENTS.md` or `docs/implementation-plan.md` applies. Accepted ADRs are append-only decisions: supersede them with a new ADR rather than rewriting their historical rationale. Minor typo or link fixes that do not change meaning are allowed.
