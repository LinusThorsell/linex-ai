# Manager configuration

`linex-manager` reads only process-environment names in the documented `LINEX_` namespace. It does not implicitly load `.env`; `.env.example` is a schema-aligned, secret-empty development template. Tests inject maps and secret readers instead of mutating the process environment.

## Requiredness matrix

“Typed, deferred” means the Manager validates the complete family if any member is supplied, but does not construct its later provider, object-store, worker, or scheduler subsystem. PostgreSQL, GitHub OAuth, M2.2 session/browser security, and M2.3 platform administration are active. The S3 and future provider families remain deferred.

| Variable                                   | Classification                   | Type, default, and owner                                                                             |
| ------------------------------------------ | -------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `LINEX_ENVIRONMENT`                        | Always required                  | Enum: `development`, `test`, or `production`                                                         |
| `LINEX_PUBLIC_URL`                         | Production required              | HTTP(S) origin; development/test default `http://127.0.0.1:8080`                                     |
| `LINEX_UI_URL`                             | Production required              | HTTP(S) origin; development/test default `http://127.0.0.1:5173`                                     |
| `LINEX_BIND_ADDR`                          | Optional, secure default         | Numeric socket address; default `127.0.0.1:8080`                                                     |
| `LINEX_TRUSTED_PROXY_CIDRS`                | Optional, secure default         | Empty by default; canonical CIDRs whose union cannot cover an address family                         |
| `LINEX_LOG_FILTER`                         | Optional, secure default         | Allowlisted tracing directives; default `linex_manager=info`                                         |
| `LINEX_DATABASE_URL`                       | Production `serve` required      | Secret PostgreSQL runtime URL; production requires `sslmode=verify-full`                             |
| `LINEX_DATABASE_URL_FILE`                  | Production required, alternative | Bounded secret file containing runtime URL; conflicts with inline form                               |
| `LINEX_DATABASE_MIGRATION_URL`             | Migration-command required       | Secret migration URL; production requires `sslmode=verify-full`; rejected by production `serve`      |
| `LINEX_DATABASE_MIGRATION_URL_FILE`        | Migration-command required       | Bounded migration-URL file alternative; rejected by production `serve`                               |
| `LINEX_DATABASE_MAX_CONNECTIONS`           | Optional, secure default         | Runtime pool maximum 1–100; default 10                                                               |
| `LINEX_S3_ENDPOINT`                        | Typed, deferred                  | HTTP(S) endpoint; required when S3 family is present; production adapter remains later               |
| `LINEX_S3_REGION`                          | Typed, deferred                  | Bounded identifier; required with S3 family                                                          |
| `LINEX_S3_BUCKET`                          | Typed, deferred                  | Bounded identifier; required with S3 family                                                          |
| `LINEX_S3_PATH_STYLE`                      | Typed, deferred                  | Boolean, family default `false`                                                                      |
| `LINEX_S3_ACCESS_KEY_ID`                   | Typed, deferred                  | Secret text; conflicts with `_FILE`; required with S3 family                                         |
| `LINEX_S3_ACCESS_KEY_ID_FILE`              | Typed, deferred                  | Bounded secret file alternative                                                                      |
| `LINEX_S3_SECRET_ACCESS_KEY`               | Typed, deferred                  | Secret text; conflicts with `_FILE`; required with S3 family                                         |
| `LINEX_S3_SECRET_ACCESS_KEY_FILE`          | Typed, deferred                  | Bounded secret file alternative                                                                      |
| `LINEX_GITHUB_OAUTH_CLIENT_ID`             | Production required              | Bounded identifier; required with the independent OAuth family                                       |
| `LINEX_GITHUB_OAUTH_CLIENT_SECRET`         | Production required, alternative | Secret text; conflicts with `_FILE`                                                                  |
| `LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE`    | Production required, alternative | Bounded secret file alternative                                                                      |
| `LINEX_GITHUB_OAUTH_MODE`                  | Optional, secure default         | `github` by default; `fake` accepted only in development/test                                        |
| `LINEX_GITHUB_OAUTH_AUTHORIZE_URL`         | Test-only family value           | Required only with fake mode; forbidden with GitHub mode and in production                           |
| `LINEX_GITHUB_OAUTH_TOKEN_URL`             | Test-only family value           | Required only with fake mode; forbidden with GitHub mode and in production                           |
| `LINEX_GITHUB_OAUTH_API_URL`               | Test-only family value           | Required only with fake mode; forbidden with GitHub mode and in production                           |
| `LINEX_GITHUB_APP_ID`                      | Optional App family              | Positive numeric ID; required with the independent App family                                        |
| `LINEX_GITHUB_APP_CLIENT_ID`               | Optional App family              | Independent App client ID; never reuse the human OAuth client                                        |
| `LINEX_GITHUB_APP_CLIENT_SECRET`           | App family alternative           | Secret text; conflicts with `_FILE`; required with App family                                        |
| `LINEX_GITHUB_APP_CLIENT_SECRET_FILE`      | App family alternative           | Bounded secret file alternative                                                                      |
| `LINEX_GITHUB_APP_PRIVATE_KEY_FILE`        | Optional App family              | Bounded binary secret file; no inline form; required with App family                                 |
| `LINEX_GITHUB_APP_WEBHOOK_SECRET`          | App family alternative           | Secret text; conflicts with `_FILE`; required with App family                                        |
| `LINEX_GITHUB_APP_WEBHOOK_SECRET_FILE`     | App family alternative           | Bounded secret file alternative                                                                      |
| `LINEX_GITHUB_API_VERSION`                 | OAuth/App shared pin             | Both independent families require the exact supported version `2026-03-10`                           |
| `LINEX_HETZNER_API_TOKEN`                  | Typed, deferred                  | Secret text; conflicts with `_FILE`; M3/M6                                                           |
| `LINEX_HETZNER_API_TOKEN_FILE`             | Typed, deferred                  | Bounded secret file alternative                                                                      |
| `LINEX_HETZNER_DEFAULT_LOCATION`           | Typed, deferred                  | Bounded identifier; required with Hetzner family                                                     |
| `LINEX_HETZNER_DEFAULT_IMAGE`              | Typed, deferred                  | Bounded identifier; required with Hetzner family                                                     |
| `LINEX_HETZNER_NETWORK_IDS`                | Typed, deferred                  | Nonempty, unique positive numeric-ID list                                                            |
| `LINEX_HETZNER_FIREWALL_IDS`               | Typed, deferred                  | Nonempty, unique positive numeric-ID list                                                            |
| `LINEX_ENCRYPTION_ACTIVE_KEY_VERSION`      | Production required              | Active AEAD writer version, subject to the database write gate after cutover                         |
| `LINEX_ENCRYPTION_ACTIVE_KEY_FILE`         | Production required              | Exactly 32 binary bytes for AES-256-GCM; file-only input                                             |
| `LINEX_ENCRYPTION_PREVIOUS_KEY_FILES`      | Staged and retained keyring      | Up to 32 `version=path` entries, each exactly 32 bytes; retained referenced versions remain required |
| `LINEX_PLANE_CRITICAL_RESERVE`             | Active M3.2 limiter              | Default 3, range 1–10; routine Plane discovery cannot consume this shared reserve                    |
| `LINEX_PLATFORM_ADMIN_GITHUB_IDS`          | Active M2.3 authority            | 1–32 unique positive signed-64-bit GitHub IDs; production requires at least one                      |
| `LINEX_CODEX_CLI_VERSION`                  | Exact deployment pin             | App-server verifies it before authenticating a ChatGPT account                                       |
| `LINEX_CODEX_CLI_UPDATE_SOURCE`            | Typed, deferred                  | HTTP(S) URL, HTTPS in production; complete with CLI version                                          |
| `LINEX_CODEX_CLI_PATH`                     | Optional device-login runtime    | Absolute path to the exact protected executable                                                      |
| `LINEX_CODEX_AUTH_DIRECTORY`               | Required with CLI path           | Manager-owned mode-0700 directory on a replica-local tmpfs                                           |
| `LINEX_WORKER_PROTOCOL_VERSION`            | Typed, deferred                  | Positive integer; complete with image version; M6                                                    |
| `LINEX_WORKER_IMAGE_VERSION`               | Typed, deferred                  | Bounded identifier; complete with protocol version                                                   |
| `LINEX_SESSION_COOKIE_NAME`                | Active M2.2 policy               | Default `linex_session` locally and `__Host-linex_session` in production                             |
| `LINEX_SESSION_COOKIE_DOMAIN`              | Active M2.2 policy               | Must be empty in every environment; all session cookies are host-only                                |
| `LINEX_SESSION_COOKIE_SECURE`              | Active M2.2 policy               | Defaults `true` in production and `false` otherwise; production cannot disable it                    |
| `LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS` | Active M2.2 policy               | 1–604800; default 604800 (7 days); pinned per session and renews at `min(24h, timeout/4)`            |
| `LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS`  | Active M2.2 policy               | 1–2592000 and greater than inactivity; default 2592000 (30 days); never extended by renewal/rotation |
| `LINEX_DEFAULT_ARTIFACT_RETENTION_DAYS`    | Optional, secure default         | 1–90; default 30; M9.4                                                                               |
| `LINEX_SCHEDULER_GLOBAL_CONCURRENCY`       | Optional, secure default         | 1–65535; default 10; M6.2                                                                            |
| `LINEX_DEFAULT_PROJECT_CONCURRENCY`        | Optional, secure default         | 1–5; default 1; M3.5/M6.2                                                                            |

## Validation and fail-closed behavior

- Production public/UI origins require HTTPS, reject paths other than `/`, userinfo, query strings, and fragments, and must use the same hostname for host-bound SameSite cookies.
- Database URLs require `postgres` or `postgresql`, a host, and a database name. Production runtime and migration URLs require exactly one `sslmode=verify-full`; local development/test modes remain available. URLs remain redacted even when parsing fails.
- Bind addresses must be concrete `IP:port` socket addresses. Trusted proxy entries must be canonical, unique CIDRs; a literal or aggregate IPv4/IPv6 wildcard is rejected.
- Forwarding metadata is used only when the immediate socket peer is in the configured trusted-proxy CIDRs. For RFC `Forwarded`, only the rightmost edge element supplies the scheme. A legacy scheme list must align one-to-one with its forwarded-for hops and only its final value is authoritative. RFC and legacy forms must agree when both are present; untrusted-peer values are ignored.
- Booleans are exactly `true` or `false`; numeric IDs are positive base-10 integers; comma lists reject empty, malformed, and duplicate entries.
- The platform-administrator list accepts at most 32 positive signed-64-bit GitHub numeric IDs. It is sorted before deriving a SHA-256 configuration fingerprint, its IDs are redacted from configuration `Debug` and logs, and production rejects an empty list. Username, email, display name, database state, or a client boolean never grants platform authority.
- Production rejects unknown `LINEX_` names. Development/test logs a name-only warning, making typos visible without logging values.
- Any partially supplied provider, Codex, worker, or encryption family fails startup instead of partially enabling a subsystem. GitHub OAuth and GitHub App are independent complete families; enabling OAuth does not require App credentials.
- Production `serve` requires one runtime database URL source, active encryption version/key file, and the complete OAuth family; rejects migration URL inputs without opening a migration secret file; and never constructs a migrator. `manager migrate` requires only the environment plus runtime and migration URLs. No setting bypasses database readiness.
- M1.5 verifies a private local bucket and a real SigV4 object round trip from narrow smoke tooling. It does not construct the Manager's production object-store adapter or pass the local S3 family into Manager. That adapter's owning package must independently enforce private storage and authorization.
- The availability-only fake Plane/GitHub/Hetzner/Codex services remain unavailable to Manager. M2.1's separate behavioral OAuth fake is selectable only through the closed `fake` mode in development/test with all three explicit endpoints. Production accepts only fixed GitHub.com origins and rejects fake mode or any endpoint override.
- `__Host-` cookies require `Secure` and no Domain. Production requires that prefix and keeps Manager/UI on one public hostname. Every environment rejects a nonempty cookie Domain; development/test remains host-only and may use separate ports on one host.

The UI reads `LINEX_PUBLIC_MANAGER_URL` as its only public runtime setting. It
must be an absolute HTTP(S) origin without credentials, path, query, or
fragment. The server hook adds only that exact origin to the generated
`connect-src`, including accepted same-host/different-port and localhost
development shapes. Its
SvelteKit hook treats `LINEX_ENVIRONMENT=production` as the HSTS switch;
development/test omit HSTS. SvelteKit's production/development CSP distinction
is selected by the build/dev mode: production builds contain no
`unsafe-inline` or `unsafe-eval`, while the Vite development server receives
only the explicit loopback HMR allowances documented in
[browser sessions and request security](browser-security.md).

## Platform-administrator rollout and drift

`LINEX_PLATFORM_ADMIN_GITHUB_IDS` is immutable for the lifetime of a Manager
process. Change it only through deployment configuration and a coordinated
restart of every Manager replica; there is no database, UI, or API mutation.
Because replicas authorize each request from their own startup value, a partial
rollout can create inconsistent authority and must not receive traffic.

An authenticated configured administrator can read only the canonical
allowlist SHA-256 fingerprint and count from
`GET /api/v1/admin/configuration`. The endpoint is itself numerically
authorized and durably audited. Compare these non-secret values across replicas
to detect drift; the IDs are never returned or logged. Operators must retain an
offline deployment-configuration recovery procedure. Online suspension rejects
self-suspension and any transition that would leave no other active Linex
account whose current GitHub numeric ID is in the configured list.

## Secret inputs

M3.1's five behavioral provider implementations live exclusively in integration
test support. They have no configuration selector, feature or production-library
export. Compiler and repository source checks enforce that exclusion. This leaves
the existing OAuth fake validation unchanged; production still rejects fake OAuth
mode, endpoint overrides and unknown `LINEX_` settings. See
[provider contracts](provider-contracts.md) for fixture and conformance setup.

Text credentials and database URLs support an inline setting or an explicit `_FILE` alternative. Supplying both fails with `conflicting_sources`; no precedence rule exists. Multiline GitHub private keys and encryption keys have file-only inputs.

The local Compose helper generates distinct operator, migration, runtime, S3, GitHub OAuth fake, and 32-byte encryption values under `.local/compose/secrets/` with owner-only permissions. These are synthetic development inputs, remain stable across `make stop`/`make dev`, and are destroyed only by the explicitly confirmed reset. Compose mounts the runtime URL, synthetic OAuth client secret, and active encryption key into Manager; only the one-shot migrator receives both database URLs. The local files are not production examples and must never be copied into `.env.example`, shell arguments, logs, CI secrets, or image layers.

Every secret file must be a readable regular file, is type-checked before and after opening, and is read through a 64 KiB bound. Reading stops after 64 KiB plus one byte so oversized input can be detected without unbounded allocation. Text files may have one terminal LF or CRLF removed; binary key files are preserved byte-for-byte. Empty, oversized, unreadable, NUL-containing, and invalid UTF-8 text inputs fail with only the setting name and a stable category. Previous encryption keys are additionally limited to 32 entries and 64 KiB total.

`SecretText` and `SecretBytes` use zeroizing storage. Their manual `Debug` output contains only the setting name and `<redacted>`; they implement neither `Display` nor serialization. Values can be accessed only through scoped closure methods. Database URLs are parsed/copied into opaque adapter-owned SQLx options inside that closure. Startup errors, tracing, HTTP errors, tests, and generated artifacts must never contain secret values or secret-file paths.

## PostgreSQL runtime behavior

The runtime pool opens lazily with zero minimum connections, a five-second acquisition timeout, ten-minute idle timeout, thirty-minute maximum lifetime, and test-before-acquire. Each connection sets UTC, `search_path=pg_catalog,linex`, `row_security=on`, and empty Linex authorization settings. Readiness performs a new three-second-bounded compatibility check on every request. See [the PostgreSQL operations guide](../operations/postgresql.md).

## Project settings resolution inputs

M3.5 captures `LINEX_DEFAULT_ARTIFACT_RETENTION_DAYS` (default 30, 1–90) and
`LINEX_DEFAULT_PROJECT_CONCURRENCY` (default 1, 1–5) in every newly resolved project
settings revision. Historical effective settings and task pins never consult later
deployment defaults. The local Compose Manager forwards these values explicitly.

Trusted deployment bounds `LINEX_SCRIPT_TIMEOUT_MIN_SECONDS` and
`LINEX_SCRIPT_TIMEOUT_MAX_SECONDS` default to 1 and 7200, as approved by the product
owner on 2026-10-28. The minimum must be 1–300 and maximum at least 1800 so the
bootstrap/app-start/validation/app-stop defaults (1200/600/1800/300 seconds) remain
valid. All effective per-stage overrides must fall within the configured inclusive
range. Each revision captures that range. M9.5 owns future revisioned platform
administration. See [project settings](project-settings.md) for exact document,
normalization, parser and later-consumer contracts.

Stage, activate and retire deployment encryption keys using the [key lifecycle runbook](../operations/credential-key-lifecycle.md).
