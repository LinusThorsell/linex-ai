# Linex

Linex is in its domain-foundation milestone. This checkout contains pinned development toolchains, framework-independent Rust domain and application library crates, mechanical dependency-boundary checks, and an independently buildable SvelteKit service shell. It does not yet contain a runnable product, API, database, worker, provider integration, or UI route.

`spec.md` is the authoritative product and architecture contract. `docs/implementation-plan.md` defines the ordered work packages used to implement it.

## Development

On NixOS, enter the pinned development environment and install the frozen JavaScript dependency graph:

```console
nix-shell
make setup
make test
```

The Nix shell provides exact Node.js, Rust bootstrap, Make, Git, and Docker client tooling. A running Docker daemon is required only for the Gitleaks checks. No credentials or local `.env` file are needed for M1.2.

See [the setup guide](docs/development/setup.md) for supported commands and [CONTRIBUTING.md](CONTRIBUTING.md) before making changes.

## License

Linex is source-available under the [PolyForm Shield License 1.0.0](LICENSE). Required attribution is recorded in [NOTICE](NOTICE). Qualified counsel review remains required before public or commercial launch.
