# CI test inventory

The [CI workflow](../../.github/workflows/ci.yml) gives each PostgreSQL job a
fresh pinned database. Its seven matrix jobs run in parallel and report
failures independently. The [database harness](../../tests/integration/postgres.mjs)
checks that every compiled PostgreSQL contract belongs to exactly one shard.
Run `nix-shell --run 'make test-integration'` for all database contracts and
HTTP verticals locally, or set `POSTGRES_TEST_SHARD` to `schema`, `providers`,
`projects`, `setup`, `workflow`, or `verticals` inside the Nix shell to select one.
The walking skeleton uses `make test-walking-skeleton`.

## PostgreSQL and Manager

| Job              | Case                                    | What it proves                                                                                                                                     |
| ---------------- | --------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| Schema           | Startup and migration harness           | Empty and upgraded databases, readiness and liveness, safe role configuration, TLS, frozen history, and query plans on a real server               |
| Schema           | M2.2                                    | All supported migration prefixes, incompatible or corrupt history, migrator concurrency, and OAuth/session persistence                             |
| Schema           | M2.3                                    | Organization membership, audit, idempotency, cursor and revision handling, and final-Owner protection                                              |
| Schema           | M2.4                                    | Project role changes and concurrent membership, promotion, and suspension                                                                          |
| Schema           | M2.5                                    | Catalog grants and policies plus runtime-role RLS and isolation                                                                                    |
| Providers        | M3.2                                    | Plane credential and operation persistence, concurrent rate admission, lease fencing, and recovery                                                 |
| Providers        | M3.3                                    | GitHub installation, repository, authorization, and operation persistence                                                                          |
| Providers        | M5.1                                    | Concurrent key rotation, retirement, retained references, and scoped access                                                                        |
| Projects         | M3.4                                    | Project mappings, lifecycle, deletion and recovery, and access                                                                                     |
| Projects         | M3.5                                    | Immutable settings revisions, conflicts, and inheritance                                                                                           |
| Setup            | M3.6                                    | Setup, webhook verification, concurrent reconciliation, and HTTP refresh regressions                                                               |
| Workflow         | M4.1                                    | Execution persistence, immutable records, assignment identities, and scoped references                                                             |
| Workflow         | M4.3                                    | Transactional state transitions, revisions, and task and execution fencing                                                                         |
| Workflow         | M4.4                                    | Durable jobs, retry and lease behavior, competing claims, and stale fences                                                                         |
| Workflow         | M4.5                                    | Outbox intent and effect reconciliation, provider state, and HTTP completion health                                                                |
| Workflow         | M4.6                                    | Task queries, ordering, Viewer-safe projections, HTTP command and removal paths, and isolation                                                     |
| HTTP verticals   | Plane connection                        | Real HTTP session, authorization, connection operations, and persisted credential confidentiality                                                  |
| HTTP verticals   | GitHub connection                       | OAuth callback, repository and admin operations, Plane ingestion, and task reads through Manager                                                   |
| HTTP verticals   | Credential connection and key lifecycle | Codex API-key and device-login scoping and leases, key rotation across retained envelope families and pins, and a plaintext scan of persisted rows |
| Walking skeleton | Fake-backed lifecycle                   | Signed ingress through durable jobs, verification, review and merge, and Plane outbox completion, with production fake rejection                   |

The migration harness and M2.2 overlap on clean installation. The harness
also verifies the deployed command, process readiness, and runtime role.
M2.2 separately exercises every supported starting prefix and rejects modified
history before a migration can apply. The provider database contracts and
HTTP verticals reuse some scenarios. Database contracts isolate transaction and
lease behavior, while HTTP verticals exercise session and permission checks and
verify that submitted credentials stay confidential. The walking skeleton
checks the ordering of effects across components. Those differences justify
keeping each PostgreSQL gate.

The setup and workflow shards build the nested Manager HTTP test binary for
their shared-database contracts. The provider and project persistence jobs can
run earlier and finish independently without that build. The setup database
fixture checks GitHub authorization and rate accounting with one observed
request. The GitHub adapter's protocol tests exercise the full HTTP sequence.

## Other CI jobs

| Job                           | Coverage and overlap                                                                                                                                                   |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Format and versions           | Enforces formatting and checks the actual pinned tool versions used by the runner                                                                                      |
| Lint and repository policy    | Runs static checks and validates the real workflow, Compose config, Rust dependency boundaries, and migration policy                                                   |
| Unit tests                    | Checks domain, application, and adapter behavior, plus negative repository policy fixtures. It repeats a few quick canonical policy checks from lint.                  |
| Generation drift and UI build | Verifies reproducible OpenAPI and client output, then compiles the deployable UI                                                                                       |
| Browser E2E                   | Runs the browser session, setup, credential flows, navigation, keyboard, and accessibility paths. API and unit tests cannot observe browser focus or network behavior. |
| Compose smoke                 | Checks images, service startup and cleanup, proxy and storage. The failure test proves that an injected error is detected and its resources are removed.               |
| Dependency and license policy | Audits resolved dependency licenses and provenance, beyond version pins                                                                                                |
| Secret scanning               | Checks Git history and working files for credentials, with fixtures for the scanner rules                                                                              |

The canonical policy checks repeated by lint and unit tests are candidates for
consolidation if the duplication becomes material. The unit job also tests
policy rejection cases, so removing that job would drop distinct coverage.
The timeout repair moves work between runners and preserves every existing test.
