# CI test inventory

The [CI workflow](../../.github/workflows/ci.yml) gives each PostgreSQL job a
fresh pinned database. Its nineteen matrix jobs run in parallel and report
failures independently. The [database harness](../../tests/integration/postgres.mjs)
checks that every compiled PostgreSQL contract belongs to exactly one shard.
Run `nix-shell --run 'make test-integration'` for all database contracts and
HTTP verticals locally, or set `POSTGRES_TEST_SHARD` inside the Nix shell to
`schema`, `plane`, `plane-admission`, `plane-recovery`, `plane-plans`, `providers`,
`github-discovery`, `projects`, `setup`, `ingestion-delivery`, `ingestion-lifecycle`,
`refresh`, `credentials`, `workflow`, `workflow-http`, `plane-vertical`,
`verticals` for the GitHub vertical, or `key-vertical`. Use `ingestion` to run
both ingestion contracts locally.
The walking skeleton uses `make test-walking-skeleton`.

## PostgreSQL and Manager

| Job                           | Case                                    | What it proves                                                                                                                                                   |
| ----------------------------- | --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Schema                        | Startup and migration harness           | Empty and upgraded databases, readiness and liveness, safe role configuration, TLS, frozen history, and query plans on a real server                             |
| Schema                        | M2.2                                    | All supported migration prefixes, incompatible or corrupt history, migrator concurrency, and OAuth/session persistence                                           |
| Schema                        | M2.3                                    | Organization membership, audit, idempotency, cursor and revision handling, and final-Owner protection                                                            |
| Schema                        | M2.4                                    | Project role changes and concurrent membership, promotion, and suspension                                                                                        |
| Schema                        | M2.5                                    | Catalog grants and policies plus runtime-role RLS and isolation                                                                                                  |
| Plane                         | M3.2                                    | Plane credential and operation persistence, stale completion ordering, lease fencing, and revocation                                                             |
| Plane admission               | M3.2 admission                          | Concurrent rate reservations, stale throttling observations, and replica restart                                                                                 |
| Plane recovery                | M3.2 recovery                           | Abandoned-check recovery, stale lease rejection, and workspace-scoped health                                                                                     |
| Plane plans                   | M3.2 query plans                        | Bounded connection, health, and limiter queries with representative data under the runtime role                                                                  |
| Providers                     | M3.3                                    | GitHub installation, repository, authorization, and operation persistence                                                                                        |
| Providers                     | M5.1                                    | Concurrent key rotation, retirement, retained references, and scoped access                                                                                      |
| GitHub installation discovery | M3.3.1                                  | Runtime-role scope, installation selection, stale completion and claims                                                                                          |
| GitHub installation discovery | M3.3.1 upgrade                          | Migration 27 preserves existing authorization state and enables discovery                                                                                        |
| GitHub installation discovery | Manager HTTP                            | Consent completion, candidate selection, replay safety, and session authorization                                                                                |
| Projects                      | M3.4                                    | Project mappings, lifecycle, deletion and recovery, and access                                                                                                   |
| Projects                      | M3.5                                    | Immutable settings revisions, conflicts, and inheritance                                                                                                         |
| Setup                         | M3.6                                    | Setup, webhook verification, concurrent reconciliation, and recovery                                                                                             |
| Ingestion delivery            | M3.6 ingestion delivery                 | Signed intake, object-write failure and replay, competing consumers, lease fencing, audit rollback, tenant isolation, and raw retention                          |
| Ingestion lifecycle           | M3.6 ingestion lifecycle                | Out-of-order events, eligibility, cancellation, suspension, browser proof renewal, and monitoring after setup changes                                            |
| Browser refresh               | M3.6 refresh                            | Three Manager HTTP refresh scenarios across independent pools using a fresh setup observation                                                                    |
| Credentials                   | M5.3                                    | Pinned credential checkout, refresh conflicts and generations, queue throttling, and isolation across executions                                                 |
| Credentials                   | M5.3 upgrade                            | Migration 26 preserves the active credential and leaves existing executions unpinned                                                                             |
| Credentials                   | M5.4                                    | Two-pool secret registry, settings and execution pins, key rotation, revoked use and queue reconciliation                                                        |
| Credentials                   | M5.4 upgrade                            | Migration 28 preserves preexisting settings and executions and keeps unresolved references ineligible                                                            |
| Credentials                   | M5.5                                    | Populated migration 29 upgrade, Owner-approved target, delayed authority and version fences, exact namespace match, and two-pool OCI admission versus revocation |
| Credentials                   | M5.6                                    | Exact stage pins, stale routing and fences, two-pool version revocation, and metadata-only audit.                                                                |
| Workflow                      | M4.1                                    | Execution persistence, immutable records, assignment identities, and scoped references                                                                           |
| Workflow                      | M4.3                                    | Transactional state transitions, revisions, and task and execution fencing                                                                                       |
| Workflow                      | M4.4                                    | Durable jobs, retry and lease behavior, competing claims, and stale fences                                                                                       |
| Workflow HTTP                 | M4.5                                    | Outbox intent and effect reconciliation, provider state, and HTTP completion health                                                                              |
| Workflow HTTP                 | M4.6                                    | Task queries, ordering, Viewer-safe projections, HTTP command and removal paths, and isolation                                                                   |
| Plane vertical                | Plane connection                        | Real HTTP session, authorization, connection operations, and persisted credential confidentiality                                                                |
| GitHub vertical               | GitHub connection                       | OAuth callback, repository and admin operations, Plane ingestion, and task reads through Manager                                                                 |
| Key vertical                  | Credential connection and key lifecycle | Codex API-key and device-login scoping and leases, key rotation across retained envelope families and pins, and a plaintext scan of persisted rows               |
| Walking skeleton              | Fake-backed lifecycle                   | Signed ingress through durable jobs, verification, review and merge, and Plane outbox completion, with production fake rejection                                 |

The migration harness and M2.2 overlap on clean installation. The harness
also verifies the deployed command, process readiness, and runtime role.
M2.2 separately exercises every supported starting prefix and rejects modified
history before a migration can apply. The provider database contracts and
HTTP verticals reuse some scenarios. Database contracts isolate transaction and
lease behavior, while HTTP verticals exercise session and permission checks and
verify that submitted credentials stay confidential. The walking skeleton
checks the ordering of effects across components. Those differences justify
keeping each PostgreSQL gate.

Each Plane ingestion shard qualifies project setup independently. The delivery
contract keeps lease recovery and raw expiry with the deliveries they inspect.
The lifecycle contract creates its own tasks through signed ingestion before
checking browser commands and the effects of setup changes.

The browser refresh and workflow HTTP shards build the nested Manager HTTP test binary
for their shared-database contracts. The GitHub installation discovery shard builds the same binary and runs its
HTTP contract before the database contracts reset the schema. The setup database
fixture checks GitHub authorization and rate accounting with one observed
request. The GitHub adapter's protocol tests exercise the full HTTP sequence.
The setup database fixture creates one missing label within the real lease and
verifies it independently. The application suite starts with an empty catalog
and verifies that reconciliation creates every required label exactly once.

## Other CI jobs

| Job                           | Coverage and overlap                                                                                                                                     |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Format and versions           | Enforces formatting and checks the actual pinned tool versions used by the runner                                                                        |
| Lint and repository policy    | Runs static checks and validates the real workflow, Compose config, Rust dependency boundaries, and migration policy                                     |
| Unit tests                    | Checks domain, application, and adapter behavior, plus negative repository policy fixtures. It repeats a few quick canonical policy checks from lint.    |
| Generation drift and UI build | Verifies reproducible OpenAPI and client output, then compiles the deployable UI                                                                         |
| Browser E2E                   | Three Playwright shards cover sessions, setup, credentials, navigation, keyboard, and accessibility. Each runs in a separate Compose stack.              |
| Compose smoke                 | Checks images, service startup and cleanup, proxy and storage. The failure test proves that an injected error is detected and its resources are removed. |
| Dependency and license policy | Audits resolved dependency licenses and provenance, beyond version pins                                                                                  |
| Secret scanning               | Checks Git history and working files for credentials, with fixtures for the scanner rules                                                                |

The canonical policy checks repeated by lint and unit tests are candidates for
consolidation if the duplication becomes material. The unit job also tests
policy rejection cases, so removing that job would drop distinct coverage.
The timeout repair moves work between runners and preserves every existing test.

Run all browser tests with `nix-shell --run 'make test-e2e'`. Set
`PLAYWRIGHT_TEST_SHARD=1/3`, `2/3`, or `3/3` in the Nix shell to match one CI
job. The matrix aims for less than ten minutes per job, including
runner setup and builds.

The isolated TLS registry and disposable rootless Docker contract is opt-in.
Run `nix-shell --run 'node tests/contract/oci/rootless.mjs'` on Linux with
Docker, user namespaces, and a local daemon that can start the nested test
runtime. The fixture uses synthetic TLS and credential material.

The M5.6 unit job runs the real Linux child contract in
`crates/manager/tests/stage_environment.rs`, plus application batch validation
and Supervisor redaction tests. Use
`nix-shell --run 'cargo test --locked -p linex-manager --test stage_environment'`
for the focused process contract. The credentials job runs
`postgres_m5_6_contract` in its disposable database. On the baseline
[CI run](https://github.com/LinusThorsell/linex-ai/actions/runs/49521270313),
the credentials job took 9 minutes 2 seconds and Unit tests took 3 minutes
24 seconds including setup. M5.6 adds one short database contract and two
process contract cases to those existing jobs.
