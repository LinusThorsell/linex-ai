# Linex AI v1 threat model

Status: M1.5 foundation baseline. Update this document whenever a trust boundary, credential flow, provider permission, public endpoint, artifact class, or worker-isolation control changes.

## Scope and security objectives

This model covers the managed v1 service described by `spec.md`: browser/UI, Manager replicas, PostgreSQL, S3-compatible storage, provider adapters, Plane/GitHub webhooks, Hetzner workers, trusted Worker Supervisor, untrusted Codex/repository processes, deployment/CI, and backup/restore.

Security objectives, in priority order, are:

1. Prevent cross-organization access and unauthorized actions.
2. Prevent the agent/repository boundary from obtaining platform, infrastructure, control-plane, Supervisor, or other-tenant credentials/data.
3. Make authoritative state and provider effects deterministic, authenticated, idempotent, fenced, and independently verified.
4. Preserve user work, evidence, and attributable audit history through failure, cancellation, retry, and provider drift.
5. Bound availability and cost abuse without weakening the first four objectives.

Repository content, Git history, Plane/GitHub content, attachments, workflows, dependencies, install scripts, Docker/Compose files, applications under test, Codex output, commands, claims, and evidence are malicious until validated. A valid tenant account does not make its input trusted.

## Assets

| Class | Assets | Required protection |
|---|---|---|
| Platform credentials | Hetzner token, GitHub App private key/webhook secret, OAuth secret, Plane webhook secrets, DB/S3 credentials, session/encryption keys | Never agent- or tenant-readable; least privilege; rotation; no logging; separate backup of encryption keys |
| Tenant credentials | Plane API keys, Codex credential versions, OCI credentials, agent environment values | Encryption at rest; explicit tenant/role/stage scope; minimum-time plaintext; no cross-tenant exposure |
| Identity and authority | Numeric GitHub identities, sessions, memberships, project roles, Plane links, admin allowlist, command decisions | Strong binding, immediate revocation, reauthorization of delayed effects, non-enumeration |
| Source and work product | Repositories, branches, commits, diffs, issue content, comments, attachments, validation, logs, evidence | Tenant isolation, integrity, bounded retention, preservation on failure, Developer+ access where specified |
| Authoritative state | Tasks, executions, transitions, settings revisions, jobs, leases, fencing tokens, outboxes, provider references | Transactional integrity, append-only history, idempotency, replica safety, recovery |
| Infrastructure | Manager/UI availability, workers, network policy, images, object/database storage, backups | Authenticated control, provenance, isolation, cleanup, restore, bounded resource use |
| Audit evidence | Audit events, raw webhook records, diagnostics, exports, deletion tombstones | Append-only integrity, safe content, correct retention, restricted access |

## Trust zones and data flows

```text
Untrusted/partially trusted external zone
  Human browser ──OAuth/session/CSRF──> UI/Manager public edge
  Plane ──HMAC webhook───────────────> Manager webhook edge
  GitHub ──HMAC webhook──────────────> Manager webhook edge
  Public internet <──────────────────> untrusted agent workload
  Provider APIs <──scoped credentials─ Manager provider adapters
                         |
Trusted control-plane zone
  Manager replicas ──tenant/admin transactions── PostgreSQL
  Manager replicas ──authorized blob access──── S3-compatible storage
  Manager replicas ──provision/reconcile──────── Hetzner Cloud
  Manager replicas <──TLS generation identity─── Worker Supervisor (root)
                   <──execution capability──────> (only while assigned)
                                                     |
Worker trust boundary                                | narrow broker/control
  Supervisor-owned identity, Git/OCI broker,         v
  firewall, resource controls                 linex-agent + Codex + repo
                                             (fully untrusted, org-affined)
```

The local/CI Compose environment is a separate non-production zone. Manager and UI are reachable only through loopback host bindings or the optional loopback Traefik edge. PostgreSQL, private S3-compatible storage, and four availability-only fake identities are isolated on purpose-specific networks with no host ports. The Manager is joined to neither the storage nor provider-fake network because M1.5 implements no production adapter. Generated synthetic credentials cross only mounted secret files into their exact local service; only the one-shot migrator receives migration authority. The Docker daemon remains a trusted host prerequisite and is never mounted into a container.

The SvelteKit server is trusted to render and proxy only what the Manager authorizes; it is not trusted with database or provider credentials. Browser state is attacker-controlled. Plane, GitHub, Hetzner, OpenAI/Codex, registries, package indexes, and S3/PostgreSQL operators are external dependencies: authenticate their interfaces, minimize credentials, validate responses, and reconcile rather than treating availability or ordering as trustworthy.

## Boundary invariants

### Public browser boundary

- Authenticate humans only through GitHub OAuth numeric identity with minimal scopes; discard the OAuth token.
- Use opaque server sessions, secure cookies, CSRF protection, OAuth state/PKCE/replay controls, and immediate invalidation.
- Authorize every API, stream, download, and action in Manager. URL organization IDs and UI hiding carry no authority.
- Produce role-specific DTOs. Never send protected fields to a Viewer or rely on client-side removal.
- Render untrusted Markdown as safe content, never raw provider/agent HTML.

### Provider/webhook boundary

- Verify exact raw bytes and constant-time HMAC before parsing; apply body/rate limits and generic failures.
- Validate delivery ID, event type, connection/installation, repository/project identity, and route through persisted mappings.
- Normalize into provider-neutral types; retain restricted raw payloads separately and briefly.
- Treat events as duplicate, delayed, missing, and out of order. Transactional dedupe plus reconciliation establishes truth.
- A comment string is not authorization; resolve provider actors to current Linex/GitHub authority.

### Tenant/database/object boundary

- Carry organization ID on each tenant request/job and on sensitive/high-volume rows; the PostgreSQL adapter begins a transaction and installs the complete typed context with transaction-local settings before tenant SQL.
- Enforce application RBAC and forced RLS independently. Missing, malformed, mixed, stale, committed, rolled-back, errored, or canceled context reveals no tenant row and permits no tenant write.
- Use separate typed audited platform-admin repositories with explicit organization/global scope, never nullable tenant filters or caller-provided administrator booleans.
- Keep the schema and every object owned by a dedicated migration login. The runtime login inherits only the fixed non-login `linex_runtime` capability and cannot own, create, alter, truncate, disable RLS, set the migration role, or inherit equivalent authority.
- Supply migration credentials only to `manager migrate`; service startup receives only the runtime credential, checks the exact schema/role/session contract, and never migrates or repairs history.
- Keep blobs private under opaque keys and strict ownership records; authorize every download or mint audience-bound URLs lasting at most five minutes.
- Commit task state, event, job, and effect intent atomically; retain immutable history/corrections.

### Manager/worker boundary

- Enroll only an expected server/generation using a hashed single-use short-lived token over TLS; fence old generations immediately.
- Per ADR-0002, the resulting generation identity authenticates connection, heartbeat, self-check, and lifecycle control only; it grants no unassigned tenant/task data access.
- Issue a separate short-lived organization/project/task/execution/generation/audience/fence-bound capability atomically with assignment. Require it for inputs, tenant credentials, broker operations, results, logs, and artifacts.
- Store both Supervisor credentials root-only and send them only in TLS authorization headers. Agent processes never receive them.
- Worker commands/results are durable, unique, acknowledged idempotently, capability-scoped, and fenced. Completion, cancellation, suspension, loss, rebuild, or replacement rejects old capabilities before relying on local cleanup.
- Stop agent work after control loss; preserve bounded diagnostics; delete a lost or uncertain worker.

### Supervisor/agent boundary

- Supervisor is root and trusted; `linex-agent`, Codex, repository code, scripts, containers, and their outputs are hostile.
- Agent has no sudo, Supervisor files/IPC, host Docker, platform/provider tokens, S3 credentials, or other tenant data.
- Supervisor brokers Git and OCI operations, validates requested scope, and removes temporary credentials before returning control.
- Enforce rootless containers, process/resource limits, reserved Supervisor capacity, and host-level IPv4/IPv6 egress policy.
- Never treat agent cleanup, tests, commits, pushes, evidence, or structured output as proof; independently inspect and verify.

### Secret exposure boundary

- Platform secrets never enter tenant secret storage or workers.
- Codex credentials and explicitly mapped environment values are intentionally readable by the agent only for their authorized execution/stage. Warn users that public egress permits exfiltration.
- Use versioned AEAD with tenant/record/type/key-version AAD; decrypt only after assignment and for minimum duration.
- Redaction, secret scanning, and cleanup reduce accidental persistence but cannot prevent an authorized-stage malicious process from exfiltrating a value.

### Development and CI boundary

- Treat Compose files, Docker build contexts, upstream images/actions, and pull-request code as untrusted supply-chain inputs. Pin external images by readable tag plus digest, actions by full commit, and build tools/dependencies by version plus checksum/lock.
- Run CI with `contents: read`, no repository/provider secrets, no `pull_request_target`, explicit job timeouts, concurrency cancellation, and no publish, push, PR mutation, cache, or artifact transfer.
- Generate only synthetic local credentials outside the tracked tree with owner-only permissions. Never interpolate them into Compose YAML, command arguments, image layers, logs, diagnostics, or CI output.
- Keep the fixed development project and every unique smoke project disjoint. Stop preserves data; reset requires exact confirmation and targets only `linex-dev`; smoke cleanup targets only its unique project labels even on failure or interruption. Never prune Docker globally.
- Local provider services prove availability only. Manager cannot reach or select them; production selection remains impossible until M3.1 introduces and rejects explicit fake configuration.
- The local S3 bucket remains private, uses opaque test keys, and is tested with a signed round trip and unsigned denial. M1.5's VersityGW image is not a production storage decision.

## Threat register

STRIDE categories: spoofing (S), tampering (T), repudiation (R), information disclosure (I), denial of service (D), elevation of privilege (E).

| ID | Category | Threat and attack path | Primary controls | Verification / owner package | Residual risk |
|---|---|---|---|---|---|
| T01 | S/E | Attacker forges login callback, fixes/replays a session, or uses a mutable username/email to become another user/admin | OAuth state/PKCE/allowlist/replay; session rotation/expiry; numeric identity/admin allowlist; exact verified email only | OAuth/session adversarial suite, M2.1–M2.3, M10.2 | Compromise of GitHub identity/provider remains an upstream account risk |
| T02 | E/I | Tenant or Viewer guesses another org/project/task/artifact ID or receives an overbroad serialized object | Explicit typed tenant context; transaction-local fail-closed forced RLS; direct org ownership; independent RBAC; non-enumerating 404; role-specific DTOs; audience URL | M1.4 tenant A/B, missing/malformed/stale context and pooled-reuse database matrix; cross-tenant API/SSE/object matrix M2.4–M2.5, M4.6, M10.2 | A migration-owner, database-owner, or control-plane compromise can bypass application guarantees; RLS does not replace RBAC |
| T03 | E/R | Revoked member uses cached authorization, open SSE, presigned URL, or already accepted merge/secret intent | Immediate session/cache/stream invalidation; ≤5-minute URLs; record acceptance; reauthorize delayed high-impact effect | Accept-then-revoke and live stream tests, M2.4, M4.6, M8.6 | Previously downloaded data and agent-exposed secrets cannot be recalled |
| T04 | S/T | Forged, malformed, oversized, duplicate, or reordered webhook creates tasks/effects or reveals a valid tenant callback | Raw-byte constant-time HMAC before parse; generic failure; limits; connection/install validation; dedupe; unique constraints; async ack | Webhook timing/fuzz/concurrency suites, M4.2, M8.1 | Stolen provider webhook secret permits authentic-looking events until rotation |
| T05 | E | Malicious comment, quoted command, bot, edited text, email, or login name authorizes work/merge | Strict parser; delivery/comment-version dedupe; ignore bots/quotes/code/removed edits; numeric/linked identity and current role | Parser fuzz/identity/race tests, M8.4 | Compromised authorized provider account can issue valid commands |
| T06 | T/R | Duplicate job, Manager crash, stale lease, delayed worker result, or out-of-order event regresses state or repeats an irreversible provider effect | Explicit transitions; row lock/revision; atomic event/job/outbox; DB leases/fences/time; idempotency/effect keys; reconciliation | Early walking-skeleton fault suite M4.7; exhaustive crash/stale-fence/multi-process suite M4.3–M4.5, M10.1–M10.3 | Provider APIs without idempotency can briefly duplicate cosmetic effects; record/reconcile identity |
| T07 | T | Codex falsely reports tests, commit, push, PR, evidence, approval, or merge success | Seal filesystem; run validation; inspect Git/path/credentials/evidence; Supervisor push; query GitHub exact SHA/state; resolve actor independently | Initial false-claim boundary in M4.7; full assertion scenarios in M7.6, M8.3, M8.6 | Some behavioral correctness is not mechanically provable; explicit uncertainty keeps PR draft/feedback |
| T08 | E/I | Repository code escapes through sudo, host Docker, Supervisor IPC/files, container privilege, kernel flaw, or resource starvation | Unprivileged user; rootless Docker; no socket/sudo; narrow IPC; root-owned paths; cgroups/limits/reserves; clean image/self-check | Worker escape/resource and combined containment suites, M6.3, M6.5a, M6.5c, M10.2 | Kernel/rootless runtime vulnerabilities can breach host; disposable single-org workers limit blast radius |
| T09 | I/E | Agent or rootless container reaches cloud metadata, private services, Manager-internal routes, SMTP, or bypasses IPv4 rules via IPv6/DNS rebinding | Host firewall covers host and containers; metadata/link-local/RFC1918/SMTP/inbound blocks; exact Manager and local-test exceptions; IPv6 parity/disable; URL/DNS/redirect validation | Egress/SSRF/rebinding matrix, M5.5, M6.5b–M6.5c, M10.2 | Public internet remains deliberately available and can receive authorized agent secrets/source |
| T10 | I | Codex credential persists in prompt, repo, Git config, process args, logs, diagnostics, artifacts, disk, or reused worker | Post-assignment encrypted delivery; execution-only mode-0700 `CODEX_HOME`/tmpfs; no env/prompt use; redaction/scans; removal before reuse; rebuild | Canary across all sinks and post-rebuild scan, M5.3, M7.4, M10.2 | Same-user malicious process can read and exfiltrate credential during execution by design |
| T11 | I/E | Env secret is over-granted, written to `.env`, exposed in output, or used after revocation | Owner value control; Operator explicit immutable stage grant; default none; direct process env; no file/API/audit; pre-stage recheck; warning/redaction | Stage/revocation/leak matrix, M5.4, M5.6 | A process already given the value may retain/exfiltrate it; redaction cannot cover every encoding |
| T12 | I/E | Registry URL/scope redirects to internal network or credentials are handed to Compose/Codex | Exact public hostname/namespace; no wildcards/private targets; DNS/redirect validation; Supervisor pre-pull with root-only temporary auth | OCI scope/SSRF/auth cleanup tests, M5.5 | Malicious registry content/image still runs inside the hostile agent boundary |
| T13 | I/T | GitHub installation token appears in remote/helper/args/logs, or malicious Git URL/submodule obtains it | Repo/operation-scoped short token; Supervisor clone/fetch/push; scrub helpers/headers; normalized remote; public submodule policy; Git URL validation | Credential canary and malicious repo config suite, M8.2 | GitHub/App compromise or provider logging is outside Linex host controls |
| T14 | T | Agent force-pushes, rewrites roots/history, changes workflow files, replaces human commits, or targets wrong branch | No force push; full-history ancestry/base/head/root/authorship/path checks; token withheld; exact remote SHA query; workflow permission gate | Git policy and human-push scenarios, M7.6, M8.2–M8.5b | Authorized human repository admins can alter branches; Linex detects and requires safe continuation/restart |
| T15 | T/E | Stale approval or merge command merges a newer unreviewed head, bypasses checks/protection, or survives role revocation | Bind approval/command to observed head; immediately requery approval/protection/checks/head and reauthorize actor; GitHub-confirmed merge only | Merge race matrix, M8.4–M8.6 | GitHub branch-rule/API semantic changes require contract updates and can pause work |
| T16 | I/E | Attachment, evidence, archive, filename, path, symlink, decompression bomb, or upload ownership escapes its execution or exhausts storage | Isolated read-only input; canonical containment; regular-file/no-symlink; type/count/size/decompression caps; exact scoped uploads; opaque keys | Malicious file corpus, M7.5, M10.2 | Antivirus is a v1 non-goal; authorized downloads may contain malicious content and need safe content disposition |
| T17 | I | Viewer, stale member, or public PR obtains source logs/evidence/export or a full repository is archived | Developer+ authorization; distinct Viewer DTO; private/audience URLs; export allowlist/exclusions; no repo archive; reauthorize notification target | Role/object/export content suite, M7.5, M9.2, M9.4 | Authorized Developers can download and redistribute content outside Linex |
| T18 | S/E | Attacker replays enrollment/generation identity, enrolls the wrong server, uses an unassigned worker to request tenant data, crosses execution audiences, or uploads late success with an old capability | 256-bit single-use token hash/expiry/server/source/generation binding; TLS; root-only rotating generation identity with no tenant authority; distinct short-lived execution/audience/fence capability; protocol check; immediate revocation | Enrollment, generation-only denial, scope/audience/replay/rotation, and stale upload suite, M6.4, M6.6 | Hetzner/control-plane compromise can falsify server identity; active root Supervisor compromise can use the current narrow capability until revoked/expired |
| T19 | I | Cloud-init/user-data/logs expose enrollment token before firewall or an agent starts early | Avoid echo; restrict/remove cached user data/logs; complete enrollment/firewall before agent process; used token stays invalid | Image boot residue and process-order tests, M6.3–M6.4 | Provider may retain user data in its control plane; short-lived single-use scope limits impact |
| T20 | I/E | Reused worker retains prior organization files/tokens/volumes or crosses tenant boundary | Occupied server remains org-affined; revoke/fence; detach volumes; provider rebuild clean image with fresh user data/generation; self-check; delete if uncertain; no snapshots | Reuse/cross-org/old-data proof, M6.6 | Firmware/provider/storage remanence is delegated to Hetzner; deletion is safest response to uncertainty |
| T21 | D | Tenant/repo consumes workers, disk/logs, provider rate budget, queue capacity, or paid billing hours | Per-user/IP/webhook limits; bounded files/logs/processes; global/project concurrency; fair scheduler; provider limiters; hourly deletion boundary | Limit/fairness/capacity/billing property/load tests, M3.2, M6.1–M6.2, M6.6, M10.3 | V1 estimates cost and has no billing/spend enforcement; administrator must monitor platform exposure |
| T22 | I/R | Logs, tracing, audits, errors, raw webhooks, or admin UI expose tokens/source/stack traces across roles | M1.3 redacted zeroizing config and bounded errors; M1.4 scoped secret-to-driver handoff, disabled SQL statement logging, safe persistence categories, generic readiness, and no raw driver error chain; later source restriction/metadata-only audit/admin crash controls | M1.3 multi-canary suite; M1.4 runtime/migration URL, hostname, username, SQL, bind-value, trace, Debug/Display/output/generated-artifact canaries; later role/audit snapshots M2.6/M9.5 | Novel encodings and third-party library logs may evade redaction; minimize plaintext at source and re-review tracing on driver upgrades |
| T23 | T/R | Settings/secret/provider changes overwrite history or make execution unreproducible | Immutable revisions/versions; CAS + ETag; execution pins resolved settings/credential/input; corrections append | Concurrent update and reconstruction tests, M3.5, M4.1, M5.4, M7.1 | External provider state can change; raw diagnostic/version metadata and reconciliation preserve explanation |
| T24 | E/I | Platform admin endpoint or maintenance action becomes an impersonation, arbitrary shell, plaintext-secret, or unaudited cross-tenant bypass | Normal OAuth; numeric admin allowlist; explicit platform context; reason/correlation audit; predefined worker actions; metadata-only secrets; persistent banner | Admin endpoint/action allowlist and audit tests, M2.3, M2.6, M9.5 | A malicious deployment operator with keys/DB access is within the trusted operational boundary |
| T25 | I/T | Logical deletion still serves data, purge deletes shared/other-tenant data, or backups unexpectedly retain recoverable tenant data | Immediate access denial; scoped tombstones/FKs; idempotent mark-sweep; recovery window; encrypted backups age out 30 days; separate key control | Delete/restore/purge/cross-tenant/backup restore tests, M2.6, M9.6a, M9.6c | Deleted encrypted data may remain in backups for up to 30 days as explicitly documented |
| T26 | T/E | Compromised dependency, image, action, CLI, generated client, or provider API change alters trusted behavior | Exact manifests/locks/features/sources/licenses; tag+digest OCI pins; full action commits; checksum-pinned tools; frozen Nix/Cargo/pnpm; ADR-0004 Rust-owned contract; two-run generation and read-only drift | M1.3 dependency provenance/license/graph and generation tests; M1.5 image/action/tool provenance plus unsafe-fixture policy and fork-safe CI; later drills M3.1, M6.3, M10.5 | Trusted upstream, registry, runner, or signing infrastructure compromise cannot be fully eliminated; digests are identity, not vulnerability proof |
| T27 | D/T | Backup is absent/corrupt, restore violates tenant isolation, encryption key is unavailable, or replicas race migrations | M1.4 explicit forward-only migrator with advisory locking, transactional files, exact checksum/version compatibility, no startup migration/downgrade/repair; later encrypted backups, separate key recovery, quarterly restore, RPO/RTO runbooks | M1.4 clean/repeat/upgrade/concurrent/failed/interrupted/corrupt/newer history and RLS isolation suite; restore rehearsal M9.6b–M9.6c/M10.5 | External DB/S3 operations and backup validity remain operator responsibilities; a committed incompatible migration requires forward recovery or verified restore |
| T28 | I/E | Malicious browser/provider content executes script, frames UI, leaks referrer, or survives organization switch in client caches | Safe Markdown; CSP/frame/referrer headers; no raw HTML; Svelte escaping; org-scoped client stores; clear streams/filters/URLs | XSS/header/multi-org browser suite, M9.1–M9.3, M10.4 | Browser extensions or compromised client device are outside server enforcement |
| T29 | S/E | A direct client or untrusted forwarding hop becomes authoritative by exploiting an overbroad proxy CIDR union or caller-controlled scheme element | ADR-0005 semantic wildcard rejection; immediate-peer trust; rightmost edge-bound RFC scheme; aligned legacy hop/scheme lists; conflicting families fail closed | Split-wildcard IPv4/IPv6, attacker-prefix, legacy-alignment, conflicting-family, and direct-spoof tests, M1.3 | A compromised trusted proxy can still assert false metadata; deployments must restrict ranges and sanitize/append headers exactly as documented |
| T30 | I/E/T | Local stack or untrusted CI change exposes credentials/internal ports, makes a bucket public, grants Manager migration/fake authority, escapes through Docker, or cleanup deletes another project | Purpose-specific internal networks; loopback-only reviewed ports; mounted synthetic files; runtime/migration separation; private-bucket/anonymous-denial contract; no privilege/host network/socket; exact project cleanup and confirmed reset; read-only secretless CI | M1.5 rendered/source negative policy fixtures, runtime inspect, credential-canary scans, proxy spoof tests, two-run/injected-failure Compose smoke, persistence/reset isolation audit | A malicious developer or CI process with host Docker access controls that daemon; local plaintext services and generated data are not production-safe |

## Abuse-case test scenarios

The following scenarios are mandatory additions to normal happy-path tests:

1. Tenant A submits Tenant B identifiers through every API, cursor, SSE resume, object download, export, webhook mapping, and worker upload route.
2. A repository attempts to read `/root`, Supervisor identity, process environments, Docker sockets, cloud metadata over IPv4/IPv6, RFC1918 hosts, and SMTP; it then exhausts CPU, memory, PIDs, descriptors, disk, and log quota.
3. A repository places canary credentials in symlinks, filenames, Git remotes, nested encodings, evidence, generated logs, crashes, and commit blobs; publication must block without echoing canaries.
4. Plane/GitHub send valid, invalid, duplicate, reordered, delayed, deleted-minimal, wrong-installation, and oversized webhook deliveries during Manager failover.
5. Cancellation/restart/worker loss occurs immediately before and after every durable transition and provider effect; stale generations attempt late result/upload/push.
6. Role, approval, head SHA, branch protection, secret grant, project state, and organization suspension change between command acceptance and effect execution.
7. A malicious attachment/evidence set uses traversal, absolute paths, Unicode edge cases, symlink swaps, archive bombs, MIME spoofing, excess count, and ownership swaps.
8. An org switches rapidly in multiple browser tabs while SSE, artifact URLs, notifications, task filters, and cached queries are active.
9. A same-org worker rebuild and a forbidden cross-org assignment search for prior files, credentials, process state, volumes, old identities, and uploads.
10. Restore a backup to an isolated environment and prove tenant/RLS separation, ciphertext-key mapping, audit integrity, retention metadata, and absence of worker snapshots.

## Security ownership and release gates

- The package implementing a control owns its first negative tests and updates this threat model if data flow or residual risk changes.
- M4.7 establishes the first cross-boundary failure-injection baseline. Later packages must extend that production-path harness rather than replacing it with disconnected end-stage tests.
- M10.2 consolidates—not postpones—security verification. Critical/high findings block release unless the product owner explicitly accepts a documented residual risk that does not weaken a spec MUST.
- Provider live tests use dedicated least-privilege tenants, repositories, installations, machines, buckets, and credentials. Test secrets are rotated or destroyed after acceptance.
- Security-sensitive failures produce stable public-safe codes and correlation IDs; detailed evidence is restricted to authorized operators and must not contain the attacked secret/source value.
- Unknown or unverifiable worker cleanup, authorization, provider truth, key availability, or transition state fails closed. Preservation of safe user work may continue, but publication, merge, reuse, or destructive effects do not.

## Explicit residual risks and non-goals

- Codex and repository processes can read and exfiltrate the organization Codex credential and environment values explicitly granted to their execution/stage. This is intentional v1 exposure and requires prominent UI warnings.
- Public worker egress and rootless Docker reduce, but do not eliminate, host escape and supply-chain risk. Disposable organization-affined workers and delete-on-uncertainty limit blast radius.
- Antivirus scanning, stable worker egress IPs, private submodules, arbitrary external MCP/plugins/skills, public previews/tunnels, billing enforcement, and automatic AI state repair are not v1 controls.
- Linex trusts its Manager/Supervisor binaries, host kernel, deployment operators, PostgreSQL/S3 security, and the authenticated provider control planes. Compromise of this trusted computing base can defeat application controls; keep it small, patched, least-privileged, observable, and recoverable.
- Authorized users can copy data they are allowed to view, and secrets already delivered to a process cannot be revoked retroactively.
