# M3.5 implementation and acceptance plan

M2R.3 and M3.4 completion records are present. The clean starting checkout embeds
schema 12; migrations 1–12 remain byte-identical. The
[completion record](../implementation-plan.md#m35-implementation-record--complete-2026-10-29)
records the implemented acceptance evidence and passing required checks.

| Acceptance                                                                | Implementation                                                                                                | Verification                                                                                                   |
| ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Every v1 setting, explicit defaults, normalization and bounded validation | Domain settings values and resolution; application Bash syntax port; bounded trusted adapter                  | Table-driven defaults, UTF-8 and numeric boundaries, invalid syntax and non-execution attacks                  |
| Immutable numbered history and one head                                   | Forward migration 13; insert-only runtime grants; project-lock transaction and snapshots of defaults/mappings | Real runtime-role races, rollback, update denial, history retention, query plans, clean/upgrade/catalog checks |
| Current authority and mapping/lifecycle reconciliation                    | Existing project transaction and ConfigureProjectSettings proofs; separate scoped administrator port          | Role/revocation/deleting/cross-tenant/pool isolation and mapping conflict tests                                |
| Task pinning without M4 persistence                                       | Application pin acquisition and retained-pin contract                                                         | Initial/retry/restart and edits/default-change tests                                                           |
| Conditional HTTP and generated client                                     | Explicit bounded DTOs, numeric revisions, ETag/If-Match, stable extractor errors                              | HTTP contracts, malformed/precondition/isolation cases, generate and generate-check                            |
| Usable editor with history/conflicts                                      | Guarded Svelte editor using generated client                                                                  | Autofixer, browser keyboard/axe, save/history/conflict and delayed-context tests                               |
| Honest readiness and future interfaces                                    | Authoritative settings validation replaces only its blocker; M5 grant metadata/generation seam                | Missing setup/Codex/machine/secret gates stay closed                                                           |

Record actual command results in the completion record. Required root-Nix-shell
gates: affected tests, fmt, lint, test-unit, test-integration, compose-smoke,
generate, generate-check, Svelte autofix, test-e2e, applicable supply-chain and
startup checks, diff check and tracked/untracked review. Physical purge, setup
orchestration, task persistence and secret values remain in their assigned packages.
