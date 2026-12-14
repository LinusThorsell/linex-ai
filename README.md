<p align="center">
  <img src="docs/assets/linex-codex-avatar.png" width="80" height="80" alt="">
</p>

<h1 align="center">Linex AI</h1>

<p align="center"><strong>From a Plane work item to a verified GitHub pull request.</strong></p>

Linex AI is an invite-only service for developers and small engineering teams. A project connects
one Plane Cloud project to one GitHub repository. Codex works on eligible tickets in on-demand
Hetzner workers, while Linex verifies results and people direct the work and approve merges.

**Development status.** Linex has GitHub sign-in, organization and project roles, Plane and GitHub
connections, versioned project settings, durable task orchestration, and encryption key rotation.
The end-to-end integration test runs the real Manager and PostgreSQL workflow with fake provider
adapters. Live worker execution, GitHub publication and merging, and Plane completion sync are later
milestones.
[Implementation plan](docs/implementation-plan.md)

## How a task moves through Linex

The v1 workflow starts when someone applies the configured trigger label (`linex` by default) to a
Plane work item.

1. **Intake.** Manager verifies the webhook and checks the current work item for eligibility. An
   eligible item gets one durable task, even if Plane delivers the event twice.
2. **Readiness.** Codex assesses the repository from a read-only checkout. If it needs clarification,
   Linex posts questions and releases the worker while it waits for an answer.
3. **Implementation and verification.** Codex implements the change. The trusted Supervisor runs
   configured validation and checks the Git changes before publishing. Manager confirms the exact
   branch head and pull request in GitHub before marking the task ready for review.
4. **Review and completion.** People steer the work from Plane or GitHub. Linex merges on an
   authorized `/linex merge` command with a current human approval and satisfied GitHub protections.
   GitHub confirmation completes the task, and a durable outbox delivers the Plane update.

## Architecture

The v1 design separates the control plane, durable storage, and worker execution. The diagram shows
the intended topology.

```mermaid
flowchart TD
    accTitle: Linex AI v1 system architecture
    accDescr: The browser connects to the UI and Manager. Manager integrates with Plane and GitHub, stores state in PostgreSQL and blobs in S3, and controls a trusted Supervisor that runs Codex on a Hetzner worker.
    Browser["Developer browser"]
    UI["Manager UI · SvelteKit"]
    Manager["Manager · Rust / Axum"]
    Plane["Plane Cloud"]
    GitHub["GitHub"]
    Postgres[("PostgreSQL")]
    Objects[("Private S3-compatible storage")]

    subgraph Worker["On-demand Hetzner worker"]
        Supervisor["Trusted Worker Supervisor"]
        Agent["Unprivileged Codex agent"]
        Supervisor -->|Runs and supervises| Agent
    end

    Browser -->|Loads dashboard| UI
    Browser -->|REST and live updates| Manager
    Plane <-->|Webhooks and API calls| Manager
    GitHub <-->|OAuth, App API and webhooks| Manager
    Manager -->|State, leases and outbox| Postgres
    Manager -->|Logs, evidence and exports| Objects
    Manager <-->|Authenticated worker channel| Supervisor
```

| Boundary                     | Responsibility                                                                                                                                                                                                                                                                          |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Manager and UI**           | The Rust modular monolith owns authorization, workflow transitions, and provider effects through explicit ports. The independently deployable UI uses the generated OpenAPI client and has no database access.                                                                          |
| **Durability and isolation** | PostgreSQL holds authoritative state, sessions, events, jobs, and outbox entries. Tenant requests enforce server-side roles and PostgreSQL row-level security. Leases and fencing let another Manager replica resume work and reject stale results. Private object storage holds blobs. |
| **Worker execution**         | The Supervisor brokers privileged operations and treats Codex results as advisory. The agent runs as an unprivileged user without platform credentials. A task retains its history across retries, each of which creates a new execution.                                               |

[Product and technical specification](spec.md) · [Threat model](docs/threat-model.md) ·
[Architecture decisions](docs/adr/README.md)

## Local development

Use the pinned Nix shell with a running Docker daemon.

```console
nix-shell
make setup
make dev
```

Open [Manager UI](http://127.0.0.1:5173) and sign in through the local GitHub OAuth fixture.
The [Manager readiness endpoint](http://127.0.0.1:8080/health/ready) is also available on loopback.
The stack generates synthetic development credentials. Run `make stop` to stop it and preserve the
local data.

| Command                      | What it checks                                                                                          |
| ---------------------------- | ------------------------------------------------------------------------------------------------------- |
| `make test-walking-skeleton` | Signed Plane intake through verified GitHub merge, Plane sync, and timeline replay with provider fakes. |
| `make test-integration`      | PostgreSQL migrations, runtime roles, row-level security, and Manager integration contracts.            |
| `make test`                  | The full repository suite, including browser, Compose, generated API, and security checks.              |

[Development setup](docs/development/setup.md) · [Local stack](docs/development/local-stack.md) ·
[Workflow integration test](docs/development/walking-skeleton.md) · [Contributing](CONTRIBUTING.md)

## Repository layout

```text
.
├── crates/
│   ├── manager/               Axum API, configuration, OpenAPI, provider wiring
│   ├── application/           Use cases, orchestration, and ports
│   ├── domain/                Domain types, policies, and state transitions
│   ├── persistence-postgres/  SQLx persistence adapters and transactions
│   ├── provider-github/       GitHub OAuth and App adapters
│   └── provider-plane/        Plane Cloud adapter
├── manager-ui/                SvelteKit dashboard and generated TypeScript client
├── migrations/                Forward-only PostgreSQL migrations
├── openapi/                   Generated Manager API specification
├── deploy/                    Docker Compose and Traefik configuration
├── tests/                     Provider, integration, and repository contracts
└── docs/                      Design decisions, developer guides, and runbooks
```

## License

Linex AI is source-available under the [PolyForm Shield License 1.0.0](LICENSE).
Copyright Linus Thorsell. See [NOTICE](NOTICE) for attribution.
