# Manager UI

This directory is the independently deployable SvelteKit 5 Node service. M2.1
provides login, OAuth completion, and no-organization-access routes. M2.2 adds
committed current-session logout, an in-memory-only synchronizer-CSRF client,
token-free multi-tab sign-out notification, and environment-specific CSP and
browser headers. It has no database access or provider credential.

M2.3 adds generated-client-backed organization listing/switching, an
active/suspended organization shell, Owner member management by exact email,
and reason-gated platform organization administration with a persistent banner.
It deliberately has no email autocomplete/directory or project UI.

M1.3 checks in the generated typed Fetch client under `src/lib/api/generated`. Rust Manager DTOs and handler annotations are its only editable source. Run `make generate` from the repository root after an intentional contract change and never edit generated files by hand.

`pnpm --filter @linex/manager-ui build` verifies the strict production CSP,
while `vite dev` uses only the explicit HMR exceptions. Run the repository's
Svelte autofixer for every changed component, then the UI check, Playwright
suite, and full `make test`. See
[`docs/development/browser-security.md`](../docs/development/browser-security.md).
