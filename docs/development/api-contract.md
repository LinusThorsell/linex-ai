# Manager API contract shell

ADR-0004 defines the public compatibility and generation policy. M1.3 reserves `/api/v1` with a public-safe JSON fallback but intentionally adds no placeholder business resources. Its only real operations are operational health endpoints.

## Health endpoints

| Endpoint            | Status | Exact body               | Semantics                                                                                    |
| ------------------- | -----: | ------------------------ | -------------------------------------------------------------------------------------------- |
| `GET /health/live`  |    200 | `{"status":"alive"}`     | The Manager process and event loop can serve a request; no external dependency is consulted. |
| `GET /health/ready` |    200 | `{"status":"ready"}`     | Configuration is valid and the database probe reports healthy.                               |
| `GET /health/ready` |    503 | `{"status":"not_ready"}` | The database probe is absent or unhealthy; no private reason is exposed.                     |

M1.4 uses the real PostgreSQL probe whenever a runtime URL is configured. It performs a fresh bounded connection, role, session, schema, RLS, privilege, and migration-history check. An absent local-development URL, unavailable database, pending/failed/drifted/newer schema, or unsafe installation returns the same public 503 without private detail. There is no production override that fakes readiness. Liveness remains 200 when readiness is 503.

Unsupported health methods return 405 through the safe error envelope. Unknown `/api/v1` paths return 404. Every response has `Cache-Control: no-store` and a Manager-generated UUIDv7 `X-Request-ID`.

## Public errors and request correlation

Public HTTP errors contain exactly one nested object:

```json
{
  "error": {
    "code": "not_found",
    "message": "The requested resource was not found.",
    "request_id": "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9"
  }
}
```

The request ID in the body matches `X-Request-ID`. Caller-supplied request IDs are removed and never become authoritative. Internal diagnostic sources, stack traces, secret values, raw input, and provider payloads cannot be mapped into this DTO.

Compatible v1 changes may add operations, error codes, or optional response fields. Renames, removals, semantic/type changes, newly required response fields, and repurposed error codes require a new API version and a superseding ADR. M4.6 owns opaque signed/server-validated cursor encoding under ADR-0004; M1.3 implements no cursors, SSE, idempotency keys, or revision APIs.

## Structured request tracing

The JSON request completion event allowlists `request_id`, HTTP method, matched route template, status code, elapsed milliseconds, trusted-immediate-proxy flag, and success/failure. It does not record the raw URI/query, request or response bodies, headers, cookies, authorization values, arbitrary error sources, or peer-supplied request IDs. Readiness warnings use a bounded internal reason enum.

## Contract generation

Rust DTOs and handler annotations are the only editable contract source. The flow is:

```text
crates/manager HTTP DTOs/annotations
  -> linex-manager openapi
  -> openapi/manager-v1.json
  -> @hey-api/openapi-ts 0.99.0
  -> manager-ui/src/lib/api/generated/
```

Run `make generate` after an intentional Rust contract change. It generates two independent temporary trees, requires byte-identical OpenAPI and TypeScript outputs, then replaces the checked-in artifacts. The generated client bundles a typed Fetch transport plus SDK functions and interfaces; generated files are not hand-edited.

Run `make generate-check` for read-only verification. It independently generates twice and compares the complete file lists and bytes with the checkout. Drift fails without first rewriting the checkout. `make test` includes this check.

The OpenAPI artifact is not served at runtime. `cargo run --locked -p linex-manager -- openapi` emits its canonical JSON form directly and does not load deployment configuration or initialize tracing.
