# Linex

Linex has completed its foundation, M2.1 GitHub OAuth identity, and M2.2 browser-session security. It now provides exact-scope PKCE authentication with GitHub's verified-primary-email prerequisite, numeric GitHub identities and verified-email snapshots, PostgreSQL-authoritative opaque sessions with pinned sliding inactivity renewal and atomic rotation/invalidation, central synchronizer-token CSRF protection, committed current-session logout, host-only cookies, hardened Manager/SvelteKit headers and CSP, and pinned database/HTTP/browser/accessibility coverage. The checkout also retains pinned toolchains/CI, explicit PostgreSQL migrations and fail-closed RLS, deterministic OpenAPI/client generation, the private local S3-compatible stack, and independently deployable Axum Manager and SvelteKit services. Organization membership/RBAC/suspension and tenant/SSE invalidation remain M2.3–M2.6; GitHub App repository integration, workers, business APIs, and production S3 remain later packages.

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
