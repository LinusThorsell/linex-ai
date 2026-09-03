# ADR-0003: Layered Rust boundaries and domain primitives

- Status: Accepted
- Date: 2026-09-03
- Deciders: Linus Thorsell
- Spec references: Sections 3, 5.3, 6.6–6.7, 7, 18, 20, 24
- Work packages: M1.2

## Context

The first Rust product crates establish dependency directions and primitive types that later transports, persistence adapters, provider adapters, and workers will consume. If those choices remain implicit, framework or provider types can leak into the domain, tenant-less or administrator-boolean call paths can become normal, and error details can cross public or trust boundaries accidentally.

Errors need particular care. Linex needs stable public-safe error codes while retaining typed source chains for internal diagnosis. A single catch-all error shared across the whole program would couple otherwise independent hexagonal layers and make it difficult to see where sensitive details must be translated or redacted.

The product owner also prefers `thiserror` for Rust error definitions and a conventional error layer owned by each layer of the hexagonal architecture. That preference is compatible with the security requirements when errors are translated explicitly at boundaries and internal diagnostic details are never treated as public representations.

## Decision drivers

- Keep domain behavior independent of application orchestration, transports, persistence, provider SDKs, runtimes, and frameworks.
- Make tenant and cross-tenant administration paths distinct in types rather than nullable organization identifiers or boolean bypasses.
- Use UUIDv7 and timezone-aware UTC consistently from the first persisted-compatible types.
- Keep public error codes stable and safe while preserving useful internal source chains.
- Make forbidden dependencies and cycles fail mechanically in repository checks.
- Add only crates, ports, and dependencies that have meaningful M1.2 behavior.

## Considered options

### Option A — One shared crate and one program-wide error type

Place primitives, application orchestration, and a universal error enum in a shared crate. This minimizes early files but makes dependency direction unclear, couples unrelated layers, and encourages internal diagnostics to propagate to public boundaries without deliberate translation.

### Option B — Layer-owned crates and errors with explicit boundary translation

Give the domain and application layers separate crates. Each present or future hexagonal layer owns its error module and typed error representation, using `thiserror` where an implementation is needed. Translate errors explicitly between layers and project only stable, safe fields into the public representation.

### Option C — Type-erased errors throughout

Use an opaque dynamic error and downcasting or string matching across layers. This is convenient for prototypes but weakens exhaustiveness, stable mapping, dependency visibility, and assurance that sensitive details are not serialized.

## Decision

Select Option B.

### Crates and dependency direction

- M1.2 creates exactly two Rust library crates: `linex-domain` and `linex-application`.
- `linex-application` may depend on `linex-domain`. The reverse dependency is forbidden.
- `linex-domain` may not depend on application, transport, persistence, provider, runtime, or framework crates or types.
- No placeholder crate is created for the Manager API, shared protocol, persistence, providers, workers, or UI.
- Repository checks inspect locked Cargo metadata, enforce the explicit crate and dependency allowlists, and reject forbidden edges and cycles.

### Domain primitives and application foundations

- Internal identifiers are concrete newtypes over UUIDv7 values. Parsing rejects other UUID versions; generation uses the UUID implementation's process-local ordering guarantee for UUIDs created in the same millisecond.
- UTC timestamps use a dedicated type that normalizes offset-bearing input to UTC, has a canonical RFC 3339 `Z` representation, and stores microsecond precision. Clock access is an application-layer port so tests can supply time explicitly.
- Actor types distinguish users from named system actors. Actor identity does not encode authorization roles.
- Tenant operations require a tenant context containing an organization identifier. Platform administration uses a separate context and an explicit platform scope; it does not use an optional organization identifier or an administrator boolean.
- The domain-event foundation contains typed metadata and tenant scope but no provider payloads, persistence/outbox behavior, transport schema, or general event-sourcing framework.
- M1.2 introduces only the non-provider clock port. Provider-neutral provider ports and their fakes remain owned by M3.1 and later packages.

### Error ownership and `thiserror`

- Every implemented hexagonal layer owns its error module and typed error abstraction. For M1.2 these are the domain error types and the application diagnostic error type. A future transport, persistence adapter, or provider adapter gets its own error type only when that layer gains meaningful behavior.
- Inter-layer signatures do not expose a universal catch-all error. A receiving layer deliberately maps a lower-layer error into its own vocabulary and retains a typed source only when useful and safe.
- Rust error implementations use `thiserror = "=2.0.20"` with default features disabled. It is pinned like every other dependency and covered by manifest, provenance, and license checks. The crate is dual-licensed `MIT OR Apache-2.0`.
- The public-safe taxonomy is separate from internal diagnostics. Stable public error-code strings are serialized manually and tested as compatibility surfaces; deriving `Error` must not determine their wire representation.
- Public errors contain only a stable code, correlation identifier, and approved safe message. Internal diagnostic errors may carry typed sources and private context, but they are not serializable and are not returned directly by a transport.
- `Display`, `Debug`, source-chain formatting, logs, fixtures, and tests must not expose credentials, provider payloads, repository source, or other sensitive values. Public projection is an explicit operation at the boundary; it is never an automatic serialization of an internal error.
- Transport-specific status mapping, response DTOs, tracing fields, and logging setup remain deferred to M1.3.

## Consequences

### Positive

- The domain remains reusable and testable without infrastructure or framework dependencies.
- Error ownership reflects architectural ownership and prevents a shared error crate from becoming a coupling point.
- Explicit translation makes redaction and stable public behavior reviewable at every trust boundary.
- Strong ID, time, actor, tenant, event, and correlation types make invalid states harder to express before persistence and APIs exist.
- The initial crate set stays small while preserving extension points for later adapters.

### Negative and residual risk

- Boundary mappings add small amounts of deliberate boilerplate.
- `thiserror` is a procedural-macro dependency and brings its pinned implementation dependencies into the lockfile.
- Typed contexts cannot by themselves authorize an action; later application RBAC and database RLS checks remain mandatory.
- A developer can still place sensitive text inside an internal source error, so redaction tests and disciplined logging remain necessary.

### Follow-up

- M1.2 implements the two crates, primitives, layer-owned errors, property/unit/compile-fail tests, and mechanical Cargo-boundary checks.
- M1.3 maps application errors to stable HTTP responses and configures safe tracing without moving transport concepts into the domain.
- M1.4 adds persistence-owned errors and maps them at the application boundary while enforcing PostgreSQL/RLS isolation.
- M3.1 and later packages add provider ports and adapter-owned errors without importing provider payloads into the domain.
- A future exception to the dependency direction, error ownership, or public-code compatibility rules requires a superseding ADR.

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| CORE-01: UUIDv7 IDs and UTC timestamps | Domain ID/time modules | Version, ordering, parsing, normalization, precision, serialization, and property tests |
| ARCH-06: modular Rust Manager | Cargo workspace and application/domain crates | Allowed-edge, unknown-member, and cycle checks |
| ARCH-07: domain independence | Cargo metadata policy and domain imports | Reverse/forbidden dependency negative tests and provider/framework import scan |
| DATA-02: explicit tenant and admin paths | Application context types | Construction/API compile-fail tests for missing tenant, nullable tenant, and boolean bypass shapes |
| API-01: stable safe errors and request correlation | Domain public error and correlation types | Exact code serialization, unknown-code rejection, safe-message, and diagnostic non-serialization tests |
| SEC-01/T22/T26: no secret or tenant leakage through errors | Layer translations and later transport/logging adapters | Synthetic canary redaction and cross-context negative tests |

## Compatibility and rollback

This decision precedes persisted Rust domain data and public APIs. Initial schemas and transports must use these primitives directly rather than create competing representations. Stable public error-code strings and serialized primitive formats are compatibility surfaces; changing them requires explicit versioning and a superseding ADR where appropriate. Before persisted data or public clients exist, rollback consists of reverting the crates and their repository policy together. After those surfaces ship, migrations and compatibility handling are required.

## Approval

This decision records the product owner's approved M1.2 design and explicit preference for `thiserror` with layer-owned errors. Linus Thorsell approved it on 2026-09-03.
