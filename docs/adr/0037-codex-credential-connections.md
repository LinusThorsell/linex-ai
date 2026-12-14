# ADR-0037 — Organization Codex credential connections

- Status: Implementation decision within approved v1
- Work package: M5.2
- Spec references: §§4.4–4.5, 5.3, 6.3, 6.7, 13.1, 15.1, 18–20
- Extends: ADR-0036

An organization has a singleton credential head. A replacement inserts an
immutable credential version and moves the head in one transaction. Removal
clears the head and advances its revision, preserving previous versions.
Every mutation compares the expected head revision, including the initial
empty revision. Tests update a health observation only for the head they
tested. Organization locking and current authority checks fence both the
provider admission and its eventual result. Project Operators receive a
safe head projection through project-scoped authorization. The envelope
store has separate forced RLS. Platform access uses the audited organization
administration routes and records the applicable access reason.

API-key validation uses the read-only, fixed-origin OpenAI models endpoint.
Its result verifies acceptance for that operation without sending a prompt
or spending inference credits. A failed check preserves the current head.
The key is never returned. ChatGPT subscription login uses the deployment's
exact Codex executable and the documented stdio app-server
`account/login/start` device-code flow. Codex CLI 0.174.0 is the qualification
baseline for the login response, completion notification and account-read
schemas. Verify that the runtime reports the configured version. After a
matching successful completion require a ChatGPT identity and plan from
`account/read`, then read the file-backed Codex auth cache as an opaque
bundle. The user-facing identity is masked. The authentication process runs
with an isolated private auth home and a cleared inherited environment.
For a saved-login test, extract only the pinned cache's access token and
account routing identifier inside the adapter. Use app-server's documented
external-token mode to make one authenticated usage read. A managed-auth
process can otherwise rotate a stored refresh token while performing a read.
The test never passes that refresh token to the subprocess and does not
retain a rate observation or change the bundle.

PostgreSQL owns the attempt and its absolute deadline, replica lease and
actor binding. The attempt records the revision it may replace. Only the
original lease owner can interact with its process or commit the bundle.
A missing or stale owner lease makes the attempt restartable from any
replica. No replica takes over another replica's auth directory or repeats
its provider login. The actor can recover an active challenge through an
authenticated read. The device code is encrypted while retained and scrubbed
when the attempt ends. The official verification URL is fixed by the
qualified provider contract and is validated before it can reach the browser.
For 24 hours, retrying device admission with the same idempotency key
returns its original attempt. The fingerprint binds the expected revision
and normalized audit reason. The organization lock serializes admission
and expired-key reuse while the earlier attempt remains in history.
When the lease holder observes revoked authority, a termination-only scope
can scrub its exact attempt and append the forbidden audit. It cannot
commit a credential. Periodic replica-local cleanup removes stale unlocked
auth homes without reading their contents.

The two new ciphertext families use independent AAD discriminators for
API keys, ChatGPT bundles and short-lived challenges. They use the existing
admitted writer, key catalog, tenant rotation scope and exact-envelope CAS.
Migration 25 installs immediate key-catalog references so the retirement
probe independently sees both families. Rotation never changes the
credential version or head.

A process-local attempt registry would lose reconnect state and could accept
a stale login after a competing replacement. Persisting the provider tokens
before verifying the head would retain material from an unsuccessful
activation. A generic OAuth implementation would couple Manager to Codex's
internal endpoints. The supported app-server interface, durable lease and
transactional head avoid those paths.
