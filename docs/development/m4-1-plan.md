# M4.1 acceptance map

External review corrections use forward migration 16 and
[ADR-0023](../adr/0023-shared-provider-delivery-identity.md): shared connection
delivery identity has separate project references, and administrative read audits
include the task UUID. Current qualification targets schema 16; the original
acceptance map below retains the initial migration-15 scope. The review map and
implementation record contain the correction tests and actual gate results.

Status: implementation delivered; final qualification is recorded in the implementation plan. Scope is persistence
only, under ADR-0001, ADR-0002 and ADR-0016. SQL starts at migration 15;
migrations 1–14 and executable bindings remain unchanged. The completed freeze baseline includes 15; later SQL starts at 16.

| Requirement                                                                          | Reuse                                                                                             | Implementation                                                                                                                                      | Regression evidence                                                                                                                     | Verification               |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- | -------------------------- |
| 1. Durable task identity, separate lifecycle/scheduling, revision and project guards | UUIDv7 IDs, project aggregate lock, settings composite key, Plane connection scope                | Relational task projection and immutable creation event; authoritative nonterminal query under project lock                                         | Concurrent duplicate identity including terminal history; foreign project/connection/settings substitution; real remap guard            | Unit, integration, lint    |
| 2. Immutable execution aggregate                                                     | ADR-0001, settings revisions, typed provider versions                                             | Insert-only definitions, snapshots/items, events, stage facts, assignment epochs, terminal result and correction chain; column-only runtime updates | Update/delete denial; snapshot preservation; retry creates another definition; terminal uniqueness; correction predecessor/actor/reason | Unit, integration, catalog |
| 3. CAS, fences and deterministic reconstruction                                      | PostgreSQL time, transaction-local context, row locks                                             | Rust structural append/reconstruction policy; task/runtime lock and CAS; contiguous immutable facts                                                 | Duplicate execution race, competing terminal writes, stale revision/epoch/fence, inconsistent history, two pools                        | Unit, integration          |
| 4. Events/commands/delivery identity                                                 | Connection ownership, provider-neutral IDs and version types; setup receipts stay separate        | Scoped immutable relational delivery and command keys, attribution and safe metadata; conflicting duplicates rejected                               | Concurrent equal/conflicting duplicates, source version/scope, no raw payload storage or setup-receipt promotion                        | Unit, integration          |
| 5. Atomic transactions and later ownership                                           | Existing fresh actor/organization/project lock order and Rust ports                               | Narrow storage contracts; creation and append/projection/result transactions; explicit unavailable credential/worker/artifact references            | Injected late failure rolls back every row; readiness/503 negatives remain                                                              | Integration, unit          |
| 6. Isolation, safe projections and least privilege                                   | Current capability grants, separate reasoned admin context, forced RLS and fixed helper allowlist | Direct organization/project composite ownership; safe task/event projection separated from source tables; insert-only history ACLs                  | Role/revocation/tenant substitution and pooled-context matrix; scoped admin audit rollback; exact grants/policies                       | Integration, lint, Compose |
| Scale and compatibility                                                              | Existing migration harness, independent catalog and freeze enforcement                            | Schema compatibility 15; clean/every-prefix upgrades; FK/access indexes                                                                             | Unforced plans over 10,000 retained tasks plus executions/history; helper/trigger/caller checks; frozen bytes/bindings                  | Integration, Compose, lint |

Required final gates: narrow tests, `make fmt`, `make lint`, `make test-unit`,
`make test-integration`, `make compose-smoke`, applicable version/license/target/
secret/failure-smoke checks, and `git diff --check`, through root Nix shell.
No UI or public API changes are planned. Ingestion/raw retention is M4.2;
transition policy is M4.3; operational leases/jobs are M4.4; delivery/outbox is
M4.5; task transport/UI is M4.6; walking skeleton remains M4.7. Credential,
worker, artifact and validator availability remains with its owning package.

The [storage guide](task-execution-persistence.md) describes the final contracts.
The [traceability and correction map](../requirements-traceability.md#m41-workflow-persistence-acceptance-and-review-map)
links each requirement/finding to the production path, regression and gate.
