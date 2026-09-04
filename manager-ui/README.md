# Manager UI shell

This directory establishes the independently deployable SvelteKit 5 Node service boundary. It intentionally has no routes, product UI, database dependency, or placeholder behavior.

M1.3 checks in the generated typed Fetch client under `src/lib/api/generated`. Rust Manager DTOs and handler annotations are its only editable source. Run `make generate` from the repository root after an intentional contract change and never edit generated files by hand.

The first product UI belongs to the later UI work packages. Until then, `pnpm --filter @linex/manager-ui build` and `pnpm --filter @linex/manager-ui check` validate only this framework and toolchain shell.
