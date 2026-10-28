# ADR-0019: Project mappings and logical lifecycle

- Status: Implementation decision within the approved v1 specification
- Date: 2026-10-28
- Spec references: §§3–6, 8.2–8.5, 18–20, 25, 33
- Work package: M3.4

## Context

ADR-0014's project identity root and role assignments already exist. Plane and
GitHub connections own discovery and retained provider authority. Lifecycle must
extend those identities, preserve their history, and deny deleted projects even
when a caller holds an earlier authorization proof. Tasks, worker capabilities,
secret grants, immutable settings and setup are owned by subsequent packages.

## Decision

Extend `projects` in place with normalized name, lifecycle, optimistic revision,
UTC update/deletion/recovery timestamps and a monotonic grant generation. A draft
may be unconfigured. A configured project has one mapping row selecting exactly
one discovered Plane project and one discovered GitHub repository. Composite
foreign keys bind every resource to its organization and connection. The Plane
workspace is part of the selection, never a globally unique provider identity.
GitHub repositories deliberately have no project-unique constraint.

A constrained lifecycle copy on the selected mapping supports a partial unique
index for enabled Plane tuples. Its deferred composite foreign key to the project
requires both lifecycle writes in one Rust-owned transaction. A similarly
constrained availability copy on role assignments permits deletion RLS without a recursive
project/assignment policy or a new RLS helper. Rust updates these copies explicitly;
no business trigger or routine is introduced. Existing assignments remain in
place through deletion/recovery; role and membership changes retain their existing
revocation semantics.

Project configuration receives scoped SELECT policies on safe Plane connection,
discovery-operation and resource metadata and GitHub connection/repository
metadata. They require the exact configured project context and current Operator
assignment. They grant no access to Plane credential versions or GitHub encrypted
authorization operations and introduce no organization-level connection mutation
permission. Membership promotion/removal has a private transaction-local
role-revocation mode, under its existing Owner/Admin lock and audit, so it also
revokes retained assignments on deleting projects. Normal context installation
clears every lifecycle/configuration/maintenance discriminator.

Ordinary project authorization and projections exclude `deleting`. Restrictive
RLS fences also reject ordinary reads of deleting project identities, mappings,
and assignments. Owner/Admin recovery uses a narrowly targeted transaction-local
recovery identifier, installed only by the separate recovery repository operation;
normal context installation clears it. The recovery projection contains only
name, ID, revision and deadline. It exposes no deleted source or mappings. Platform
operations remain separate, organization-scoped, reasoned and audited.

Lifecycle changes serialize after current actor/organization authority and lock
the project. They compare revisions, decide in Rust using database-observed time,
and atomically append audit and immutable lifecycle records. Deletion requires
an exact typed normalized current name, advances the grant generation, and records
queued/active cancellation and grant-revocation barriers. Restore is allowed only
strictly before the seven-day deadline and returns `disabled`; it never enables
work, undoes cancellation, or restores revoked grants. Disable records a queued
cancellation barrier while active work may continue. Physical purge remains M9.6a.

The application defines explicit work-interlock and lifecycle-barrier contracts.
Before task persistence exists the production interlock explicitly reports that
absence; it does not invent tasks, a scheduler, jobs, workers or an outbox. M4 must
read nonterminal tasks under the same project lock and consume barriers in its
normal cancellation path; M5 must bind grants to the generation and revoke under
that same lock. Tests exercise nonterminal work and barrier decisions now. No
external side effect is executed by this package.

Readiness is an application-owned list of verified prerequisites. M3.4 checks
persisted resource selection/availability and reports settings, Plane setup,
Codex health, machine and secret validation as explicit blockers until their
own packages supply authoritative checks. No public input or production fake can
mark them healthy. The domain enable transition and database uniqueness are tested
with independent synthetic facts; production cannot enable incomplete setup.

Creation is Owner/Admin only with exact idempotency replay; mapping/name and
lifecycle configuration permit Operator authority. Deletion/recovery remain
Owner/Admin only. Lists are bounded keyset pages and projections separate Viewer
operational metadata from configuration. Browser requests capture organization
and route generation across every await and reload after creation.

## Alternatives and consequences

A second project root would break existing role identity. Repository-only routing
would choose arbitrarily among valid projects; later event consumers must resolve
persisted task/branch/PR identity and reject repository-only ambiguity. A process
callback or synchronous provider action could lose deletion effects on restart.
Persisted barriers preserve their meaning without implementing M4 orchestration.
New definer helpers or broad deleted-row access are unnecessary.

Forward migration 12 is the only SQL addition. Migrations 1–11 and the ADR-0016
helper allowlist remain unchanged. Deployment applies the migration before rolling
out the Manager. Rollback uses a compatible binary or verified restore.

## Verification

M3.4 requires domain lifecycle/permission/readiness/interlock/routing matrices,
real runtime-role concurrency/CAS/idempotency/rollback/recovery-time/isolation
contracts, exact schema/ACL/RLS catalogs, migration upgrades/freeze/helper checks,
API contracts, generated-client drift and guarded keyboard/axe browser paths.
The implementation record must report actual results before package completion.
This decision neither changes product policy nor claims separate owner approval.
