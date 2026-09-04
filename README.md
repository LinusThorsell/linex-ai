# Linex

Linex is in its foundation milestone. This checkout contains pinned development toolchains, framework-independent Rust domain/application crates, a hexagonal PostgreSQL adapter with explicit migrations and fail-closed RLS, a runnable Axum Manager contract shell, typed secret-safe configuration, real database readiness, deterministic OpenAPI/client generation, mechanical dependency checks, and an independently buildable SvelteKit service shell. It does not yet contain provider or worker integrations, authentication, business repositories/APIs, or UI routes.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

## Development

On NixOS, enter the pinned development environment and install the frozen JavaScript dependency graph:

```console
nix-shell
make setup
make test
```

The Nix shell provides exact Node.js, Rust bootstrap, Make, Git, OpenSSL, and Docker client tooling. A running Docker daemon is required for Gitleaks and the pinned disposable PostgreSQL integration suite. Tests generate only synthetic credentials and require no persistent database or local `.env` file.

See [the setup guide](docs/development/setup.md), [configuration reference](docs/development/configuration.md), and [API contract guide](docs/development/api-contract.md), plus [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## License

Linex is source-available under the [PolyForm Shield License 1.0.0](LICENSE). Required attribution is recorded in [NOTICE](NOTICE). Qualified counsel review remains required before public or commercial launch.
