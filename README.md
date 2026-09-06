# Linex

Linex has completed its foundation and M2.1–M2.3 identity and tenancy slice. It provides exact-scope PKCE GitHub authentication, current verified-email snapshots, PostgreSQL-authoritative opaque global sessions, central synchronizer-token CSRF, and UUIDv7 organizations with Owner/Member membership, exact-email admission of existing active accounts, deterministic final-Owner protection, user/organization suspension, and immutable numeric-ID platform administration. Every M2.3 tenant table starts with forced RLS; every membership mutation and cross-tenant admin read/mutation receives durable safe audit treatment; mutable resources use revisions/ETags and creation uses scoped idempotency. The generated API client drives the repository-wide shadcn-svelte Manager UI for authentication, accessible organization switching, Owner management, and reason-gated administration while preserving unrelated organization sessions. Project roles, business tenant repositories, the complete audit/export and deletion product, providers, workers, tasks, SSE, artifacts, and production S3 remain in their owning later packages.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

## Development

On NixOS, enter the pinned development environment and install the frozen JavaScript dependency graph:

```console
nix-shell
make setup
make test
```

Start the detached local stack with `make dev` and stop it without deleting data with `make stop`. The Nix shell provides exact Node.js, Rust bootstrap, Make, Git, OpenSSL, Docker client, and Docker Compose tooling. A running Docker daemon is required for the local stack, Gitleaks, PostgreSQL integration, and Compose smoke tests. Tests generate only synthetic credentials and require no real provider resource or local `.env` file.

See [the setup guide](docs/development/setup.md), [local stack guide](docs/development/local-stack.md), [GitHub OAuth guide](docs/development/github-oauth.md), [browser-session security guide](docs/development/browser-security.md), [configuration reference](docs/development/configuration.md), and [API contract guide](docs/development/api-contract.md), plus [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## License

Linex is source-available under the [PolyForm Shield License 1.0.0](LICENSE). Required attribution is recorded in [NOTICE](NOTICE). Qualified counsel review remains required before public or commercial launch.
