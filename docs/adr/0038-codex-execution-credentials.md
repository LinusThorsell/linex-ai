# ADR-0038 — Codex execution credentials

- Status: Implementation decision within the approved v1 specification
- Work package: M5.3
- Spec references: §§11.2, 13.1–13.2, 15.1, 17, 25.2
- Extends: ADR-0002, ADR-0036, ADR-0037

An execution pins the organization's credential version at creation. Its
credential lease is internal to Manager. Checkout locks the authoritative
organization, project and current execution runtime before opening an
envelope. The version comes from the immutable execution. Credential head
replacement leaves existing pins intact. Explicit removal revokes access
while the head is empty. The later authenticated Supervisor endpoint must
independently authorize its generation and execution capability before
calling this port.

A version starts at generation zero. The current refresh row points to one
encrypted replacement bound by AAD to its tenant, pinned version and unique
refresh record. The pinned adapter qualifies the returned cache against the account in the
current bundle. An accepted refresh atomically replaces this row against the
previous generation. Each checkout records its result so a replay cannot
advance the generation again. Refresh material from losing transactions is
discarded.
Rotation changes only the physical envelope and cannot advance the
generation. The key catalog and admitted writer rules apply to refreshes.

Checkout ordering and the one restart decision use PostgreSQL. Only an
execution that authenticated with an older generation may take the restart.
Expiry, revocation and fence advancement invalidate in-flight reports.
Observations carry the checkout order and generation. A delayed result cannot
replace newer observations, including a newer authorized credential check,
or write another version's state. Credential
failure recording uses a separate transaction from independently verified
execution outcomes. The tenant queue cursor and reset deadline are durable.
Reconciliation uses PostgreSQL time and preserves scheduling conditions
recorded by other gates.

Codex's managed auth cache is opaque at the Manager boundary. The documented
external-token mode requests a refreshed access token from its host. It
provides no supported endpoint for the host to exchange the saved refresh
token. The trusted runtime will return a refreshed managed cache through the
execution port. Direct calls to internal token endpoints would require
depending on an undocumented API. Authenticated delivery and runtime
materialization belong to M7.4.
