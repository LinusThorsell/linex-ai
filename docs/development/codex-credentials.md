# Codex credential connections

Organization Owners manage their organization's credential from **Codex
credentials**. Platform Administrators open the organization administration
route with an audit reason. Operators see the active credential's safe
metadata and health on their assigned project's configuration page.

## Provider configuration

OpenAI key checks send one authenticated GET to the fixed
[OpenAI Models endpoint](https://developers.openai.com/api/reference/resources/models/methods/list).
The submitted key needs permission to list models. A successful check
confirms the key can authenticate to that endpoint without running inference.
The Manager API accepts key submissions through a trusted TLS-terminating
proxy that supplies the validated HTTPS scheme.

For ChatGPT device login, install the exact deployment-pinned Codex CLI in
a protected executable path. The qualification baseline is
[Codex CLI 0.174.0](https://github.com/openai/codex/releases/tag/rust-v0.174.0).
Set `LINEX_CODEX_CLI_VERSION`, `LINEX_CODEX_CLI_UPDATE_SOURCE`,
`LINEX_CODEX_CLI_PATH`, and `LINEX_CODEX_AUTH_DIRECTORY` on each Manager
replica. The last two values are absolute paths. Give the Manager user a
private mode-0700 directory on a replica-local tmpfs. Docker deployments
can mount the binary read-only and use a separate writable tmpfs for auth.
A replica verifies the CLI version before starting the process. The
availability-only Compose Codex stub is for infrastructure health checks.

The device challenge uses the [Codex app-server auth contract](https://learn.chatgpt.com/docs/app-server#3b-log-in-with-chatgpt-device-code-flow).
The Owner opens the official device page and enters the code before the
attempt expires. Device login must be enabled in the user's ChatGPT security
settings or workspace policy. Reloading Linex recovers the actor's current
attempt from PostgreSQL. If it reports that a restart is required, create a
new attempt and use its new device code. The operation retains the active
credential until authenticated completion replaces it.

The pinned app-server provides account and plan metadata through
`account/read`. The app-server uses
[file-backed credentials](https://learn.chatgpt.com/docs/auth#credential-storage)
in a private temporary home during sign-in. For **Test credential**, Manager
passes only the saved access grant and account routing ID to the supported
external-token interface and performs an authenticated usage read. This
avoids exposing the managed refresh token to a process that might proactively
rotate it. The adapter records safe utilization and reset observations and discards private provider errors.

## Storage and key lifecycle

Migration 25 installs the singleton credential head, immutable credential
versions, and durable device attempts. Migrations 1–24 remain frozen.
Both encrypted families register their key version under normal writer
admission and count toward readiness and retirement. Rotation changes the
physical envelopes while the active head and logical pins remain stable.
See [ADR-0037](../adr/0037-codex-credential-connections.md) and the
[key lifecycle runbook](../operations/credential-key-lifecycle.md).

The Manager stores no plaintext device code or credential in application
tables. It displays the device code only to the current initiating actor
during the live attempt. Only the API key suffix and masked ChatGPT account
metadata are returned after activation. Attempts use a twenty-second
renewable lease with an absolute ten-minute deadline. Pending challenge
material is scrubbed when the attempt becomes terminal. A separate local
cleanup loop removes recoverable abandoned auth homes after a replica
restart. It does not read or retry their auth material.

## Execution use

Migration 26 adds execution credential pins, the current encrypted refresh
generation, rate state, and bounded queue reconciliation. Migrations 1–25
remain frozen. On an existing database the migration preserves all versions
and pre-existing unpinned execution history. Use the normal migration step
before rolling out schema-26 replicas.

The Manager execution credential port opens the pinned version after
checking the current assignment and fence. An active replacement keeps old
pins usable. Removal revokes every earlier version, including after a later
reconnect. PostgreSQL orders observations by checkout and gives each
execution one restart on a newer generation. Repeated authentication or
refresh conflicts require credential recovery. Rate-limited work resumes once
its reported reset is due and the existing scheduling gates permit it.

Codex CLI 0.174.0's generated app-server schema and the
[official account rate-limit contract](https://learn.chatgpt.com/docs/app-server#6-rate-limits-chatgpt)
specify the primary and secondary usage windows, whole percentages and
Unix-second reset observations. Missing information remains unknown. The
Manager returns the safe credential health, utilization, reset and last-use
metadata through the credential API. Worker delivery and
execution-only `CODEX_HOME` remain in M7.4.

Run the two-pool credential contract and populated migration-25 upgrade in
the root shell.

```sh
nix-shell --run 'node tests/integration/postgres.mjs --codex-execution'
```

[ADR-0038](../adr/0038-codex-execution-credentials.md)
