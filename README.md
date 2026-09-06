# Linex

Linex has completed its foundation and now includes M2.1 GitHub OAuth identity: exact-scope PKCE authentication with GitHub's verified-primary-email prerequisite, numeric GitHub identities and verified-email snapshots, an atomic minimum final-format server-side session handoff for the read-only self endpoint, login/no-organization-access UI, a behavioral OAuth fake, and pinned HTTP/browser/accessibility coverage. The checkout also retains pinned toolchains/CI, explicit PostgreSQL migrations and fail-closed RLS, deterministic OpenAPI/client generation, the private local S3-compatible stack, and independently deployable Axum Manager and SvelteKit services. Organization membership/RBAC, the full M2.2 session lifecycle and CSRF system, GitHub App repository integration, workers, business APIs, and production S3 remain later packages.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

## Development

On NixOS, enter the pinned development environment and install the frozen JavaScript dependency graph:

```console
nix-shell
make setup
make test
```

Start the detached local stack with `make dev` and stop it without deleting data with `make stop`. The Nix shell provides exact Node.js, Rust bootstrap, Make, Git, OpenSSL, Docker client, and Docker Compose tooling. A running Docker daemon is required for the local stack, Gitleaks, PostgreSQL integration, and Compose smoke tests. Tests generate only synthetic credentials and require no real provider resource or local `.env` file.

See [the setup guide](docs/development/setup.md), [local stack guide](docs/development/local-stack.md), [GitHub OAuth guide](docs/development/github-oauth.md), [configuration reference](docs/development/configuration.md), and [API contract guide](docs/development/api-contract.md), plus [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## License

Linex is source-available under the [PolyForm Shield License 1.0.0](LICENSE). Required attribution is recorded in [NOTICE](NOTICE). Qualified counsel review remains required before public or commercial launch.
