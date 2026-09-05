# Linex

Linex is in its foundation milestone. This checkout contains pinned development toolchains and CI, a hardened one-command local Compose stack, framework-independent Rust domain/application crates, a hexagonal PostgreSQL adapter with explicit migrations and fail-closed RLS, a hot-reloading Axum Manager contract shell, typed secret-safe configuration, real database readiness, deterministic OpenAPI/client generation, private local S3-compatible storage, bounded availability-only provider service identities, and an independently deployable SvelteKit development shell with HMR. It does not yet contain provider or worker integrations, authentication, business repositories/APIs, a production S3 adapter, or UI routes.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

## Development

On NixOS, enter the pinned development environment and install the frozen JavaScript dependency graph:

```console
nix-shell
make setup
make test
```

Start the detached local stack with `make dev` and stop it without deleting data with `make stop`. The Nix shell provides exact Node.js, Rust bootstrap, Make, Git, OpenSSL, Docker client, and Docker Compose tooling. A running Docker daemon is required for the local stack, Gitleaks, PostgreSQL integration, and Compose smoke tests. Tests generate only synthetic credentials and require no real provider resource or local `.env` file.

See [the setup guide](docs/development/setup.md), [local stack guide](docs/development/local-stack.md), [configuration reference](docs/development/configuration.md), and [API contract guide](docs/development/api-contract.md), plus [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## License

Linex is source-available under the [PolyForm Shield License 1.0.0](LICENSE). Required attribution is recorded in [NOTICE](NOTICE). Qualified counsel review remains required before public or commercial launch.
