# ADR-0021: Version-bound project setup and webhook verification

- Status: Implementation decision; webhook compatibility/boundary approved by Linus Thorsell
- Date: 2026-10-29
- Spec references: §§4–6, 8–10, 15, 17–20, 24–25, 32–33
- Work packages: M3.6; ingestion remains M4.2
- Supersedes in part: §9.1's adapter event-name baseline only, under the explicit owner approval below

## Context

Setup must independently observe provider prerequisites without enabling later
credential, machine, secret or task workflows. Existing project mappings and
immutable settings are the configuration authority. Plane offers manual webhook
creation, not an assumed creation or test API. Official documentation now
describes v2 `workitem.*` events alongside deprecated legacy webhooks, while the
specification names legacy `issue`/`issue_comment` event families.

## Decision

Extend the existing aggregate and provider ports. Persist bounded setup attempts,
immutable observations and narrowly scoped label-effect intents. Before provider
I/O, commit intent and pin configuration/credential versions and current actor
authority. Recheck authority and fences before every request and result commit.
No database transaction spans provider I/O. Use the existing shared Plane limiter.
An uncertain label create must first reconcile by a complete independent listing;
absence is not permission to blindly repeat an uncertain create. Ambiguous names
block selection; persist exact external identities after independent observation.
Projects selecting the same Plane resource share a durable resource lease and
per-label effect coordination. These contain only connection/resource/effect
routing facts, never another project's configuration or credentials. Current
project authorization is required on every use. Independently observed labels
can be recreated after later deletion; unresolved creates cannot be repeated.

Persist an opaque random 256-bit project callback locator and immutable encrypted
webhook secret versions using ADR-0017's AEAD, with tenant/project/record/type/key
binding. Replacement advances aggregate concurrency and invalidates verification.
No plaintext retrieval, shared API-key exposure, callback URL in audits/logs, or
browser credential persistence is introduced. Callback knowledge is routing only.

Accept legacy and v2 event envelopes at the adapter boundary. Verify HMAC-SHA256
over exact received bytes with constant-time verification before parsing. Validate
bounded headers, event family and the selected project. Record only safe delivery
verification metadata tied to the current mapping/settings/secret generation.
This observation means **authenticated delivery observed**, not ingested, processed
or schedulable. There is no browser-controlled success flag or invented ping API.

Until M4.2 supplies durable normalized ingestion, callbacks return **503**, including
authenticated work deliveries. No production event receives a success response
while its contents are discarded. UI instructions explain this boundary and tell
users to disable the Plane webhook after testing until ingestion is available.
M4.2 owns durable deduplication/event normalization, accepted-event acknowledgement,
raw storage/seven-day retention and subsequent eligibility/task processing. Setup
receipt metadata is not a substitute for those records. Ingestion remains a
separate explicit readiness blocker. Codex health, machine authority and secret
verification also remain blocked until real validators exist.

Readiness decisions stay in Rust and consume current persisted facts. Settings,
mapping, credential, webhook-secret and permission changes cannot inherit older
observations. Owner connection management and assigned Operator project management
retain their existing boundaries. Separate scoped administration requires a
current administrator and audited reason. Viewer projections remain unchanged.

## Alternatives and consequences

A fake test endpoint or secret-presence check could falsely qualify setup.
Acknowledging and discarding events loses user work. Implementing general ingestion
and task orchestration here crosses the M4 gate. Signed real delivery observation
with non-success acknowledgement supplies the smallest honest setup seam, at the
cost of Plane retrying and potentially disabling a webhook before ingestion ships.
The UI must explain that consequence and recommend disabling after the test.

GitHub setup extends the existing App adapter with an independently admitted
inspection. Installation tokens are reduced to Metadata/Contents **read** on one
selected repository, within the approved App grant. Read the configured target
branch (or independently observed default), exact commit and complete active
rulesets. Persist safe normalized facts under the same aggregate/fence, and reuse
the shared installation budget through a project-scoped RLS policy. Operators do
not acquire organization connection-management authority. Known required-signature
rules block readiness. Classic branch-protection signature policy remains explicitly
unknown: its Administration permission is outside the approved grant, so execution
must independently enforce that v1 incompatibility under spec §§2 and 10. No new
App permission or execution capability is requested.

Use new forward migrations starting at 14; retain every migration 1–13 byte.
No stored routine, business trigger or RLS-helper exception is authorized.

## Approval and sources

On 2026-10-29 Linus Thorsell explicitly approved: “Approve dual-format setup
verification and explicit 503 boundary” in response to the precise event-format
conflict and proposed metadata-only verification seam. No other specification,
role, permission or credential-exposure change is approved by that decision.

Reviewed official [Plane webhook documentation](https://developers.plane.so/dev-tools/intro-webhooks)
on 2026-10-29: raw HMAC verification, v2 dot-notation events, legacy deprecation,
workspace-level manual creation, and no dedicated test API. Label/state REST stays
on the existing v1 contract. Regression and gate evidence belongs in the
[M3.6 acceptance map](../development/m3-6-plan.md) and completion record; this ADR
does not claim implementation or passing verification.

GitHub setup endpoint contracts: [branch reads](https://docs.github.com/en/rest/branches/branches?apiVersion=2026-03-10) and [active branch rules](https://docs.github.com/en/rest/repos/rules?apiVersion=2026-03-10).
