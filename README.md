# Linex

Linex has completed its foundation and M2.1–M2.4 identity, tenancy, and authorization kernel. It provides exact-scope PKCE GitHub authentication, current verified-email snapshots, PostgreSQL-authoritative opaque global sessions, central synchronizer-token CSRF, UUIDv7 organizations with Owner/Member membership, exact-email admission of existing active accounts, deterministic final-Owner protection, suspension, and immutable numeric-ID platform administration. M2.4 adds a minimal project authorization root, persistent Operator/Developer/Viewer assignments, sealed capability-specific grants, durable authorization generations, and fresh rechecks for delayed high-impact effects. Every tenant table through M2.4 starts with forced RLS; authority changes and cross-tenant admin access receive durable safe audit treatment; mutable resources use revisions/ETags and creation uses scoped idempotency. The generated API client includes the reason-gated project-role contract, while the shadcn-svelte UI intentionally exposes no unusable role controls before M3.4 creates projects normally. Business tenant repositories, complete project lifecycle and mappings, the audit/export and deletion product, providers, workers, tasks, SSE, artifacts, and production S3 remain in their owning later packages.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

ADR-0016/M2R has moved PostgreSQL business behavior into typed Rust and frozen rewritten
migrations 1–8. M2R.3 passed its confirmed fixed-project reset, clean schema-8 bootstrap, final
catalog/plan qualification, and verification gates on 2026-09-09. Milestone 2R is complete and
Milestone 3 may begin in the implementation-plan order.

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
