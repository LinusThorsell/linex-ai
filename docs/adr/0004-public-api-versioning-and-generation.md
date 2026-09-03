# ADR-0004: Public API versioning and generated client contract

- Status: Accepted
- Date: 2026-09-03
- Deciders: Linus Thorsell
- Spec references: Sections 18, 21.1, 22, 24, 26, 32–33
- Work packages: M1.3, M4.6

## Context

M1.3 introduces the first Manager HTTP transport, public error envelope, OpenAPI document, and generated TypeScript client. These are compatibility and security boundaries: a transport must not serialize internal diagnostics, generated artifacts must not drift from the Rust implementation, and later APIs need clear rules for compatible evolution.

The initial shell has real health operations but no business behavior. It must reserve `/api/v1` without inventing placeholder endpoints, and it must leave signed cursor implementation to M4.6 while fixing the compatibility constraints that implementation must follow.

## Decision drivers

- Preserve the stable safe error codes and correlation primitive established by ADR-0003.
- Prevent internal errors, source chains, secrets, or untrusted values from entering public responses or generated artifacts.
- Make one reviewed Rust contract generate reproducible OpenAPI and a callable typed client.
- Give later API packages an additive compatibility policy without partially implementing them.
- Keep generation available on every supported Nix host without an additional host-global tool.

## Considered options

### Option A — Rust contract with checked-in OpenAPI and generated Fetch client

Annotate explicit Rust transport DTOs and handlers, emit canonical OpenAPI from the Manager binary, and generate a checked-in TypeScript Fetch client with a pinned Node tool. CI recreates both stages in temporary directories and compares bytes before changing tracked files.

### Option B — Hand-authored OpenAPI

Maintain a YAML or JSON document separately from handlers. This avoids Rust annotation dependencies but creates two editable contract sources and makes handler drift easier.

### Option C — Types-only client generation

Generate TypeScript interfaces and hand-write requests. This leaves request construction, response discrimination, and operation naming outside the drift-checked contract.

## Decision

Select Option A.

### Public namespace and compatibility

- Public REST APIs live under `/api/v1`. M1.3 installs that versioned router and a safe fallback but no placeholder business operation.
- The real liveness and readiness operations remain at `/health/live` and `/health/ready` and are the only initial OpenAPI operations.
- The OpenAPI document is a checked-in build artifact and is not served by a runtime endpoint in M1.3.
- Compatible changes may add operations, error codes, and optional response fields. Existing clients must tolerate unknown response fields and error codes.
- Removing or renaming an operation or field, changing a field's meaning or type, making an optional field required, or repurposing an error code is incompatible and requires a new API version plus a superseding ADR.
- Dates use canonical RFC 3339 UTC and enum strings remain documented compatibility surfaces.
- M4.6 cursor values must be opaque, signed or server-validated, bound to their documented sort/filter semantics, and bounded by the specified page limits. Their cryptographic encoding remains an M4.6 decision and must not leak into public resource models.

### Public errors

- HTTP errors use one nested envelope containing exactly `code`, `message`, and `request_id`:

  ```json
  {
    "error": {
      "code": "not_found",
      "message": "The requested resource was not found.",
      "request_id": "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9"
    }
  }
  ```

- The HTTP layer explicitly maps ADR-0003's `PublicError.correlation_id` to `request_id`. Internal diagnostics are never serialized directly.
- Existing error codes and approved messages are not changed or repurposed. Transport-required codes may be added compatibly.
- Every response carries the Manager-generated UUIDv7 identifier in `X-Request-ID`. A caller-supplied value is never authoritative.

### Contract and generation source of truth

- Explicit Rust handlers and transport DTO annotations are the only editable OpenAPI source.
- `linex-manager openapi` emits canonical OpenAPI without loading deployment configuration or initializing tracing.
- `openapi/manager-v1.json` and `manager-ui/src/lib/api/generated/` are checked in and must not be hand-edited.
- The TypeScript generator is exact-pinned `@hey-api/openapi-ts` with its bundled zero-dependency Fetch client, TypeScript types, and SDK plugins.
- `make generate` intentionally updates owned artifacts. `make generate-check` creates two independent temporary outputs, requires them to be byte-identical, and compares the complete generated trees with the checkout without rewriting it. CI and normal verification use the check target.
- Generator upgrades require provenance, license, lockfile, deterministic-output, and compatibility review. A changed generated diff is reviewed as code.

## Consequences

### Positive

- The Rust transport, published contract, and UI client cannot drift silently.
- The generated client contains callable typed Fetch operations rather than interfaces alone.
- Safe error projection and request correlation are explicit and independently testable.
- No Java or globally installed generator is required.

### Negative and residual risk

- The selected generator is pre-1.0, so even pinned upgrades can produce large output changes.
- Checked-in generated code increases repository size and requires deliberate regeneration.
- Additive enum/error-code evolution still requires consumers to implement unknown-value handling correctly.
- OpenAPI describes the contract but cannot prove runtime authorization or redaction behavior; transport and adversarial tests remain mandatory.

### Follow-up

- M1.3 implements the initial health contract, safe fallback/error mapping, generation, and drift checks.
- Later packages add only real operations to the Rust contract and regenerate both artifacts in the same change.
- M4.6 records and tests its cursor encoding beneath the compatibility rules in this ADR.

## Requirement and verification links

| Requirement or invariant | Enforcement point | Required test/evidence |
|---|---|---|
| API-01: versioned REST, stable safe errors, deterministic contract/client | Manager HTTP/OpenAPI modules and generation tooling | Exact response tests, OpenAPI snapshots, two-run determinism, generated-tree drift check |
| SEC-01/T22: no internal or secret material in public errors | Explicit diagnostic-to-HTTP projection | Canary scans across errors, tracing, OpenAPI, and generated TypeScript |
| CI-01/T26: pinned reproducible generated artifacts | Cargo/pnpm locks, pin/license checks, `make generate-check` | Provenance/license checks, byte-identical generation, dirty-artifact negative test |
| M4.6 cursor compatibility | Later task API contract | Opaque/tamper/sort/filter/page-bound tests |

## Compatibility and rollback

Before a generated client is consumed, this boundary can be rolled back by reverting the Manager crate, artifacts, generator dependency, and repository checks together. After consumers rely on `/api/v1` or an operation/error shape, rollback must preserve that contract or introduce a new version; deleting or silently changing it is not permitted.

Generation itself does not migrate persisted data. Reverting a generator version requires restoring the matching lockfile and byte-identical artifacts together.

## Approval

Linus Thorsell approved these public API, forwarding, secret-input, production-validation, and generation decisions in the M1.3 implementation plan on 2026-09-03.
