# Provider contracts

The application owns `crates/application/src/ports/providers/`. These are library
ports, with no product routes, live effects, credentials, SDKs, transport DTOs,
scheduler, limiter, persistence, or outbox. ADR-0003 authorizes this dependency
direction; ADR-0001/0002 remain binding on later execution/worker implementation.
No additional architecture decision or ADR is introduced. M1.2, M1.5 and the final
M2R.3 records apply: Milestone 3 is unblocked and M2.6 stays skipped.

## Operations and consumers

| Port/module                      | Initial operations                                                                                              | Later consumers/extensions                                                                         |
| -------------------------------- | --------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `TicketProvider` / `ticket.rs`   | Page/read work items in a connection/project namespace; post and independently observe an origin-marked comment | M3.2 discovery/health; M3.6 label mappings; M4.2 normalized ingestion; M8.7 comments/labels/states |
| `GitProvider` / `git.rs`         | Page/read selected repositories; exact ref/head observation; post/observe comment; page collaboration facts     | M3.3 App discovery; M8.1–M8.7 authenticated events, PR/review/check/merge operations               |
| `ComputeProvider` / `compute.rs` | Selected-machine availability; create; observe resource or provider action; delete                              | M6.1–M6.6 pricing/allowlists, provisioning, rebuild/IP/volume reconciliation                       |
| `AgentProvider` / `agent.rs`     | Bounded invocation; observe pending/completed/process failure/provider failure/malformed output; cancel         | M7.1–M7.6 full structured result, pinned runtime and independent verification                      |
| `ObjectStore` / `object.rs`      | Bounded private put, metadata, read, exact-key delete                                                           | M7.5 production S3/artifacts; M9.4 export chunks; M9.6a purge                                      |

Later operations add specific typed methods and their applicable shared tests.
They do not introduce a generic JSON dispatcher, vendor payload domain model,
new provider, public object, credential-bearing DTO, or a downstream workflow in
M3.1. OAuth login remains independent of repository operations. M3.3 owns the
GitHub App REST-version pin and permissions; its verified adapter and applicable
shared read contract are documented below.

## Scope and normalization

Every tenant method requires the existing sealed `TenantContext` plus a full
`ResourceScope` (organization, internal connection UUIDv7, external namespace).
Individual resources retain that binding. External identifiers are bounded opaque
strings, unique only inside the owning connection/resource namespace. Resource
bindings are routing facts: consuming application operations must perform current
RBAC and resource-ownership checks before using a port. Persisted operations retain
RLS. M3.1 introduces no alternative authorization/service path.

Compute uses sealed `ComputeContext`, obtainable publicly only from existing
global `PlatformAdminContext`. Organization-scoped administrators and tenant
contexts cannot manufacture it. A crate-private constructor reserves the existing
trusted Manager application path for later jobs; it exposes no route or selector.
Compute accounts and provider server/action IDs remain platform resources. Agent
invocation bindings carry organization/connection/project/task/execution identity;
they neither create immutable execution history nor grant worker authority.
Generation identities, capabilities, audiences and fencing stay with ADR-0002/M6.4.

List requests explicitly bound pages to 1–100, default 25; zero/oversized inputs
fail rather than clamp. Only ticket discovery, repository discovery, and
collaboration list operations paginate. Continuations are opaque, bounded to
1024 bytes and adapter-validated against operation, organization, connection,
namespace, resource where relevant, page bound and snapshot expiry. The fixture
semantics use stable ID order on a fixed discovery snapshot and supplied delivery
order on collaboration observations; duplicate/stale observations are preserved.
Changing the fixture snapshot must expire its continuations. Invalid, expired,
and substituted continuations have distinct typed failures. No silent partial
pagination, no unsupported-as-empty conversion, and no invented listing for other
ports is permitted.

Missing resources/namespaces return `Missing`, denial returns `Denied`;
`InvalidData`, `Throttled`, `Transient`, `Permanent`, `Unsupported`, `Conflict`, and
invalid input/continuation outcomes remain distinguishable. No hidden retry or
workflow transition occurs. Rate observations retain optional remaining count,
UTC reset and retry seconds. Application policy owns pauses/backoff/reconciliation.
Work-item text, collaboration bodies, claims, inputs and bytes are untrusted and
redacted under ordinary formatting. Adapters bound parsing/cardinality before
constructing normalized values; request text is at most 32 KiB, identifiers 256
bytes, versions 128 bytes. Ref heads require exact canonical 40/64-character Git
object IDs. Agent output is explicitly 1–65536 bytes; oversized output becomes
malformed while preserving the diagnostic reference. Object calls operate on
chunks of at most 10 MiB; empty chunks are valid. Larger logs/exports need bounded
chunking in their consuming packages. Object metadata is actual length/SHA-256,
keys are trusted-caller-generated opaque 256-bit values, and key collisions with
different content fail. No anonymous or URL fallback exists.

## Effects and observations

Every effect includes an internal UUIDv7 `ProviderEffectId`; results retain the
provider identity and declare `Native`, `Reconciled`, or `NotGuaranteed`
deduplication. A stable Linex identity does not promise exactly-once provider
execution. The fake can exercise each declaration; without deduplication, repeated
attempts may produce different provider identities. The shared suites accept that
explicit outcome while requiring stable identities when deduplication is reported.
The fake detects changed effect inputs, including content/resource/audit meaning;
this isolated fixture bookkeeping is never Manager idempotency authority.

A confirmed failure has `EffectCertainty::Rejected`. An effect committed before
its response was lost returns `Unknown`, retaining any available action identity.
That error stays uncertain until a separate read qualifies what happened. The
suites observe comments by marker, machines by provider action and resource,
invocations by provider identity, and objects by exact key/content. They do not
retry an uncertain create/invocation to discover its result. The lost-response
fixture models headers/action identity received before response-body loss; total
transport loss with unknown identity needs adapter protocol tests and later
durable reconciliation. Adapters must never fabricate an identity when unavailable.

Provider delivery/resource versions and available timestamps are observations,
not a total order or authoritative task state. Agent completion contains advisory
claims only; it cannot become a remote Git observation, validation exit record,
verified push or merge. Cancellation remains explicit and delayed completion
cannot replace the canceled fixture outcome. M7 owns actual process-tree cleanup.

### Git publication, approval and merge in M4.7

`GitPublicationProvider` looks up ready publication by exact repository and
effect identity. It may report confirmed absence only from a complete and
current observation of that effect. Publication qualification also observes
the branch independently and compares its head with the checked commit and
the ready PR. M8 owns the live publication adapter and recovery protocol.

`GitReviewProvider` qualifies the PR head, eligible human approval, checks and
protections in one normalized observation. `GitMergeProvider` uses the same
read contract immediately before the head-bound mutate call. It then observes
the merge independently by repository, PR and effect identity. The Git lease
records when the send may have crossed the provider boundary. Manager observes
an unresolved send under the original effect identity after takeover.
[Walking skeleton](walking-skeleton.md) · [ADR-0034](../adr/0034-leased-merge-effect-admission.md)

## Diagnostics

`ProviderMetadata` is separate from normalized values: provider kind, operation,
optional request/delivery/action identities, requested/observed versions and rate
facts. Unknown versions stay `None`. Safe diagnostic projections expose only
categories, version-known flags and rate facts; identifier/version strings remain
redacted even when providers place unsafe text in them. Values/errors are not
serializable public DTOs, and provider errors expose no raw source chain.

`RestrictedDiagnostic` bounds adapter-local raw material to 64 KiB, zeroizes its
buffer and redacts `Debug`. It has no raw getter, serialization, public payload
API, or storage implementation. A later explicitly authorized restricted sink
may consume this opaque envelope through an adapter-owned implementation; raw
access is reserved for audited Platform Administrator diagnostics, never ordinary
logs, tenant DTOs or generic error reporters. That sink must supply its own access
and retention checks before exposing material. Adapters must remove known
credentials before restricted storage; administrative access never authorizes
plaintext credential retrieval. M4.2/M8.1 own restricted raw webhook
storage and seven-day retention. M3.1 persists no raw material.

## Behavioral fixtures and reusable suites

`tests/contract/providers/fake.rs` implements all five ports in isolated shared
fixture state, with separate `Control`. `FakeFactory::with_data` configures resource
IDs, scopes, versions, head and deduplication. Controls set the synthetic clock, inject one operation failure,
expire continuations, change availability, independently complete machines or
invocations, and supply duplicate/stale ticket/collaboration observations. Synthetic
identities and completion order are deterministic. No wall-clock sleep, uncontrolled
network, external account or production configuration is involved.

`tests/contract/providers/suites.rs` exports async `ticket`, `git`, `compute`,
`agent`, and `object`. Each accepts a `FixtureFactory` returning its port,
`FixtureControl`, and independent `FixtureData` oracle. Expectations never inspect
fake internals. Later adapters include this module in integration tests using
`#[path = "../../../tests/contract/providers/mod.rs"] mod contracts;`, implement a
separate factory/control pair against their HTTP/CLI/S3 protocol fixture, and run
the applicable async suite on their runtime. A factory can hold asynchronously
prepared fixture resources. `FixtureData` maps logical fixture slots to real external
IDs, and records expected versions/head; it does not require vendor IDs to be
internal UUIDs. `suites::run` is only an immediately-ready fake runner; async adapter
fixtures await the suites directly. Protocol signatures, origins, scopes, parsing,
permissions and live compatibility supplement these shared expectations later.

No fake is compiled/exported by a production library, feature, selector or product
route. Compile-fail tests and the production source check enforce this exclusion.
Existing OAuth fake production rejection remains tested. The four Compose WireMock
services are still availability-only; their health checks prove no behavior.
VersityGW's infrastructure smoke client remains separate from a production S3
adapter. Manager gets no new network, endpoint or credential.

## Acceptance evidence and commands

All Rust tests below run in normal CI through `make test-unit`; architecture and
freeze checks also run in `make lint`. No new manual-only target is required.

| Acceptance case                                                                | Named tests / shared suite coverage                                                                                                                     | Verification target           |
| ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- |
| Baseline + separate metadata                                                   | `ticket_provider_conformance`, `git_provider_conformance`, `compute_provider_conformance`, `agent_provider_conformance`, `object_store_conformance`     | `make test-unit`              |
| Pagination + invalid/expired/scope-bound cursors                               | Ticket and Git suites (both Git listings); `harness_detects_dropped_ticket_page`                                                                        | `make test-unit`              |
| Organization/connection/resource isolation                                     | Ticket, Git, Agent, Object suites; platform account binding in Compute; `harness_detects_git_connection_loss`                                           | `make test-unit`              |
| Denial, missing, throttling/reset, transient/permanent/malformed/unsupported   | All five suites, including rejected effects and independent state reads where applicable                                                                | `make test-unit`              |
| Repeated and ambiguous effects                                                 | All five suites; `non_idempotent_providers_do_not_promise_exactly_once_effects`; `harness_detects_false_compute_success`                                | `make test-unit`              |
| Duplicate/stale/delayed observations                                           | Ticket/Git delivery/version facts, ordered manual Compute/Agent completion; explicit Agent cancellation                                                 | `make test-unit`              |
| Agent claims/malformed/cancel                                                  | Agent suite; `harness_detects_agent_malformed_output_loss`; claim-to-remote-head compile failure                                                        | `make test-unit`              |
| Object bounds/hash/exact delete/denial                                         | Object suite; `provider_values_reject_invalid_bounds_without_reflecting_inputs`; `harness_detects_suppressed_object_denial`                             | `make test-unit`              |
| Safe formatting/errors/chains/logs + honest versions                           | `provider_diagnostics_redact_credentials_payloads_source_and_error_chains`; alternate versions in `alternate_fixture_factory_runs_all_shared_contracts` | `make test-unit`              |
| Production exclusion + existing identity                                       | Fake-import compile failure; `production modules cannot import the behavioral conformance fixtures`; existing OAuth/config tests                        | `make test-unit`, `make lint` |
| Dependency/payload/unknown crate/reverse edge/cycle + frozen database boundary | `rust-boundaries.test.mjs`, `postgres-boundary.test.mjs`, `migration-freeze.test.mjs`                                                                   | `make test-unit`, `make lint` |

`all_five_ports_preserve_controlled_reset_time` additionally checks that all five
ports retain a configured reset timestamp; it runs through `make test-unit`.

The object suite independently calculates byte length and SHA-256 for put receipts,
reads, and uncertain-put reconciliation. `harness_detects_matching_incorrect_object_metadata`
and `harness_detects_incorrect_uncertain_put_metadata` require it to reject adapters
whose read and metadata responses agree on incorrect content metadata while put
receipts remain correct. `alternate_fixture_factory_runs_all_shared_contracts`
supplies distinct known requested/observed Git versions; `git_provider_conformance`
also checks that unknown versions remain unknown. These regressions run in
`provider_contracts` through `make test-unit`.

Focused runnable commands:

```sh
nix-shell --run 'cargo test -p linex-application --test provider_contracts --test provider_value_bounds --locked'
nix-shell --run 'cargo test -p linex-manager --test provider_diagnostic_safety --locked'
nix-shell --run 'node --test tests/repository/rust-boundaries.test.mjs tests/repository/postgres-boundary.test.mjs tests/repository/migration-freeze.test.mjs'
```

The M3.1 handoff results belong to its implementation record. That package added
no forward migration or PostgreSQL boundary-authority/observation changes;
migrations 1–8 remain permanently frozen. No downstream implementation, M4.7
walking-skeleton acceptance, live-provider qualification, durable ingestion,
worker isolation, artifact authorization or independent verification workflow is
claimed from these library contracts.

## M3.2 Plane adapter qualification

`linex-provider-plane` implements fixed-origin project discovery and work-item
read/list operations. `TicketDiscoveryProvider` and `TicketRequestAccess` add
typed workspace discovery and current authorized credential admission. The
application session owns DB-coordinated admission, fresh authorization and AEAD
checkout; the adapter owns every HTTP path, header, response shape and cursor.

`suites::ticket_reads` factors the existing read/normalization/bounded traversal
cases. The original full `suites::ticket` calls the same helper and retains all
its remaining pagination, failure, effect and adversarial cases. `FixtureData`
now supplies the expected ticket label as an independent oracle value; the
original fake retains its synthetic default while Plane supplies a valid
external UUID. The TLS-backed independent factory lives only in
`crates/provider-plane/tests/support/protocol.rs` and runs on Tokio. It is
compiled through a `cfg(test)` module, with no production selector or export.

The exact shared adapter coverage is `ticket_reads`, plus independent TLS
origin/header/work-item path, redirect/proxy/pagination exfiltration, scope and
page substitution, normalization, additive-field, denial/missing/throttle,
oversize/malformed and credential-echo tests. Comments, webhook ingestion and
other Ticket effects remain unsupported and full Ticket conformance is not
claimed. Every earlier full-port and deliberately broken fake test remains.
Run `nix-shell --run 'cargo test -p linex-provider-plane --lib --locked'` for the
adapter fixture and `make test-unit` for all shared contracts. See
[the connection guide](plane-connections.md) for integration/browser evidence,
operational bounds and explicit live-provider qualification scope.

## M3.3 GitHub App qualification

`tests/contract/providers/git_read.rs::repository_read` extracts the applicable
repository observation contract. The full M3.1 `suites::git` invokes it for its
real `GitProvider::read_repository` calls; the GitHub App TLS fixture invokes it
for the real `inspect_repository` future. It verifies exact resource scope,
default reference and supplied request/API-version observations, preserving
unknown headers as unknown. Each fixture supplies its own oracle. The alternate
factory uses a different default branch, numeric IDs, request identity and API
versions; `shared_git_read_contract_rejects_changed_scope_reference_and_version`
proves that corrupted observations fail the shared contract.

The App fixture additionally verifies independent RS256 signatures, exact
single-repository metadata-token requests, ownership checks, complete internal
GitHub pagination, additive fields, missing/denied/throttled responses,
post-response revocation, token-echo rejection and raw-body HMAC. It remains
`cfg(test)` support without a production endpoint selector. M3.3's user-token
discovery consumes a complete bounded snapshot; it does not manufacture a
`GitProvider` cursor or implement future collaboration methods to run a suite.
M8 effect/head/collaboration conformance is not claimed by the read subset.

`make test-unit` runs both shared and actual-adapter tests. `make test-integration`
also runs `postgres_m3_3_contract` and `git_connection_vertical_contract` through
real session, encryption, authority, application and runtime-role SQL boundaries.

Repository inspection carries a separate optional initialization observation.
Configured default-ref metadata is never evidence of a commit or branch; the
GitHub Metadata-only adapter reports initialization as unknown, including for
empty repositories returning `default_branch: "main"`. Application readiness
keeps unknown initialization `unchecked`. Provider TLS fixtures and application
policy tests cover unknown/empty/initialized independently.

## M3.6 setup extension

[Project setup and readiness](project-setup.md) documents the new project-scoped verification flow, migration 14, current-observation and authorization fences, later readiness blockers and owner-approved webhook 503 boundary. Existing connection/settings history and authority boundaries remain binding. The [acceptance map](m3-6-plan.md) tracks the new contract, runtime-role, HTTP and browser checks; it does not claim later ingestion or execution is implemented.

## M4.2 Plane delivery ingestion

The adapter implements `TicketWebhookVerifier` for exact-byte authentication
and normalization of work item and comment events. Its setup-verification
function still requires a project identity. Ingestion can separately retain
minimal deletes and comments as unconfirmed events. Provider versions remain
unknown unless supplied as versions by the provider. Delivery and event IDs
identify observations and never order work-item state.

`TicketReadFactory` creates the existing fixed-origin adapter with fresh,
lease-bound credential admission through the shared Plane limiter. The
eligibility service uses its independent exact-item read. Raw payloads use
the private S3 `ObjectStore` adapter and conditional exact-key writes. See
[Plane delivery ingestion](plane-delivery-ingestion.md) for the operational
contract.

## M4.5 completion comment delivery

The [provider outbox](provider-outbox.md) consumes the task transition ledger
through the existing `TicketProvider` comment operations. The PostgreSQL
contract uses an independent synthetic ticket store without native
deduplication. It qualifies exact post and observation, loss of a provider
response with and without an action identity, and restart after acceptance.
The fixed-origin live adapter still reports both comment operations as
unsupported.
