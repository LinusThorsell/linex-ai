# Manager UI shell

This directory establishes the independently deployable SvelteKit 5 Node service boundary for M1.1. It intentionally has no routes, product UI, generated API client, database dependency, or placeholder behavior.

The first product UI belongs to the later UI work packages. Until then, `pnpm --filter @linex/manager-ui build` and `pnpm --filter @linex/manager-ui check` validate only this framework and toolchain shell.
