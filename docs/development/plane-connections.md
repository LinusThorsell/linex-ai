# Plane organization connections (M3.2)

Organization Owners manage Plane Cloud connections from the organization’s
**Plane connections** link. Supply a display name, the workspace slug from the
Plane URL, and an API key. The key is write-only and cleared from the form when
submitted. No browser storage holds it. Duplicate connection and project names
include stable, non-secret identifiers in selection controls.

**Test** checks access to the selected workspace’s project listing. **Discover**
traverses that listing and exposes resources only when the bounded traversal is
complete. Project selection is an inspection aid: it does not create a Linex
project mapping or enable automation. A successful check does not validate
webhooks, labels, project settings, GitHub access, or scheduling. Those remain
M3.3–M3.6 and later milestone responsibilities.

## Provider qualification

The implementation was checked against the official Plane documentation on
2026-10-23:

- [Project listing](https://developers.plane.so/api-reference/project/list-projects)
  requires a workspace slug; Linex does not invent account-wide workspace
  enumeration. The fixed API origin is `https://api.plane.so/`.
- [The v1 API introduction](https://developers.plane.so/api-reference/introduction)
  documents `per_page`, `value:offset:is_prev` continuations, and the remaining
  and UTC epoch reset headers. The adapter constructs validated query values;
  provider-supplied URLs never become request targets.
- [Work-item reads](https://developers.plane.so/api-reference/issue/get-issue-detail)
  use `/work-items/`, with expanded state normalized at the adapter boundary.
  The adapter has no `/issues/` request path. Comments and other effects remain
  unsupported until their assigned packages implement them.

The adapter sends keys only in `X-API-Key`, disables redirects and ambient
proxies, requires HTTPS, limits response bytes to 1 MiB, uses pages of at most
100, and rejects traversal beyond 20 pages. Requests have a ten-second deadline
and three-second connection timeout. A process-local 32-request semaphore is
only an availability bound; PostgreSQL owns shared admission and throttle state.
Additive fields are tolerated. Echoed credentials, malformed shapes, excess
cardinality, unsafe identifiers, and arbitrary pagination URLs fail safely.

## Operations and replica behavior

Create/list/read/remove and request/poll operations live under
`/api/v1/organizations/{organization_id}/connections/plane`. Administrator routes
use the separate `/api/v1/admin/organizations/...` path, current numeric
administrator authorization, a reason, and durable access audits. They expose
the same safe DTOs. No role receives plaintext retrieval.

Creation uses `Idempotency-Key`. Operation requests use both `If-Match` and
`Idempotency-Key`; removal requires `If-Match`. Mutable connection responses
carry `ETag: "rev-N"`. Lists use a tenant/page-bound cursor with a validated
persisted boundary, default 25 and maximum 100. Exact expired idempotency keys
are replaced under a per-key lock independently of any cleanup backlog.

An operation returns immediately with a durable identifier. Polling can resume
pending work or an expired 90-second lease on another Manager replica. Each
attempt is bounded to 75 seconds at composition and at most four attempts.
Current Owner or administrator authority is rechecked before every credential
checkout. HTTP calls hold no database transaction or lock. A completion must
match its lease fence, connection revision and immutable credential version.
Newer observations win by the connection’s serialized check sequence, so delayed
checks cannot replace newer health. Removal increments the revision, cancels
pending operations and immediately prevents another credential checkout.

New requests reclaim abandoned admission slots after 90 seconds beyond the
latest creation, lease, or retry deadline, using database-observed time. Reclaimed
operations are canceled, fenced and audited; exact idempotency replays retain
their original operation. Active leases and future retries keep their slots.
Recovery therefore needs no operation identifier retained by the browser.
Connection health and its timestamps use only observations for the configured
workspace; checking another workspace retains its result on that operation.

Health categories distinguish untested, observed access, denial, missing
workspace, throttling, unavailable provider, and invalid responses. Retry state
is safe metadata; throttling does not mean the key is invalid. Poll-driven
recovery requires an authorized consumer to poll; this package adds no periodic
health scheduler or general Milestone 4 queue.

The PostgreSQL limiter reserves each request atomically per connection across
pools/replicas, using database-observed UTC and conservative remaining/reset/
Retry-After observations. Routine work preserves `LINEX_PLANE_CRITICAL_RESERVE`
(default 3, range 1–10) from the adapter’s documented 60/minute default.
Responses cannot replenish a live budget or shorten an active throttle.
Application retry policy uses bounded exponential backoff and secure jitter.

Operators retain only the existing project-health capability seam. M3.4 must
resolve the authoritative selected mapping before returning that projection.
There is no organization-level Operator endpoint or temporary bypass.

## Encryption prerequisite and SQL

[ADR-0017](../adr/0017-plane-connections-and-encryption-prerequisite.md) records
AES-256-GCM, random nonces, and length-delimited organization/connection/record/
type/key-version AAD. Key material uses the existing mounted active/previous
configuration and must contain exactly 32 binary bytes. New writes use the
active version; previous versions remain available for historical ciphertext.
Startup on a compatible schema and every readiness check fail closed if a
required version is missing. Plaintext buffers are redacted and zeroized where
practical; API, audit and diagnostic projections omit ciphertext and values.

M3.2 delivers the reusable encryption envelope and keyring prerequisite. M5.1
still owns resumable administrative rotation, CAS re-encryption, retirement and
backup-age verification. There is one encryption mechanism. Key-version labels
remain conservatively required after logical removal until that future
retirement proof exists. Back up encryption material separately from PostgreSQL.

SQL changes in this package are exclusively
`00000000000009_plane_connections.sql`. Migrations 1–8 remain frozen. Migration
9 adds forced-RLS tenant rows, immutable versions/observations/discovery facts,
fenced operations, limiter/idempotency rows, exact indexes/constraints/grants,
and a non-secret deployment key-reference index. It adds no routine or business
trigger and uses exactly the existing RLS helpers. Rollout runs the explicit
migrator before schema-9 Managers; schema-8 serving compatibility is not claimed.
Correct a deployed failure with a forward migration or verified restore.

## Verification

`make test-unit` runs encryption/AAD/policy/limiter units, TLS protocol fixtures,
the reusable Ticket read/list subset and every pre-existing conformance and
adversarial case. Plane’s fixture factory supplies independent external IDs,
labels, version expectations and response data. It does not claim full Ticket
effect conformance. Protocol fixture code and behavioral controls are test-only.

`make test-integration` runs all earlier PostgreSQL contracts, M3.2’s separate-pool
limiter/isolation/fencing/history tests, and `plane_connection_vertical_contract`
through real session middleware, Rust authorization, application operations,
AEAD, PostgreSQL and RLS. Its provider-port fixture checks real authorized key
checkout. The production HTTP adapter is independently qualified by TLS tests.

`make test-e2e` includes the Owner keyboard/axe flow, safe role/error handling,
duplicate-name selectors, incomplete-page invalidation, prompt key clearing,
and delayed read/create/operation/CSRF responses across organization and route
switches. These focused browser cases use generated clients with mocked Manager
responses; the real API/state boundary is covered by the integration contract.
An additional browser regression signs in with the local OAuth fixture and
creates/removes a connection through the real Manager, including CSRF and
persistence across reloads, with a synthetic key and no Plane provider request.
It also checks native workspace validation, responsive administrator banners,
favicon delivery, keyboard focus, accessibility and browser console errors.
Live Plane qualification remains explicit and optional.

Some Chromium builds report `web-share` as an unrecognized Permissions-Policy
feature. Both services retain `web-share=()` so browsers implementing Web Share
receive the restrictive empty allowlist required by ADR-0010. That warning is
expected on builds without the feature; it does not indicate a failed request.

## M3.6 setup extension

[Project setup and readiness](project-setup.md) documents the new project-scoped verification flow, migration 14, current-observation and authorization fences, later readiness blockers and owner-approved webhook 503 boundary. Existing connection/settings history and authority boundaries remain binding. The [acceptance map](m3-6-plan.md) tracks the new contract, runtime-role, HTTP and browser checks; it does not claim later ingestion or execution is implemented.
