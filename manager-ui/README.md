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

ADR-0013 applies the shadcn-svelte design system to the complete Manager UI,
including login, OAuth completion, no-access, tenant, and platform-admin routes.
Official registry source lives under `src/lib/components/ui`; Linex-specific
compositions live one level above it. The registry source is emitted by the
official shadcn-svelte CLI—copying it into the application is shadcn's normal
distribution model, not a handwritten parallel kit. The Nova/neutral semantic
theme uses Tailwind CSS 4, Lucide icons, and a locally bundled Inter variable font. Authored
routes and compositions do not define local style blocks or handwritten button,
input, select, or textarea primitives. Use the shadcn-svelte CLI and repository
skills when adding or updating registry components; do not copy a second UI
system into a route. Use `Item` for structured rows, `Breadcrumb` for hierarchy,
`DropdownMenu` for compact resource actions, `AlertDialog` for destructive or
authority-reducing confirmation, and `Spinner` inside pending controls.
Application components may coordinate Linex API and session behavior, but must
compose registry primitives rather than reimplement their visual or interaction
behavior.

The root layout renders the shared shadcn `Breadcrumb` for every known route.
Route patterns define the hierarchy centrally; organization pages publish only
their loaded display label through layout-scoped context.

M1.3 checks in the generated typed Fetch client under `src/lib/api/generated`. Rust Manager DTOs and handler annotations are its only editable source. Run `make generate` from the repository root after an intentional contract change and never edit generated files by hand.

`pnpm --filter @linex/manager-ui build` verifies the strict production CSP,
while `vite dev` uses only the explicit HMR exceptions. Run the repository's
Svelte autofixer for every changed component, then the UI check, Playwright
suite, and full `make test`. See
[`docs/development/browser-security.md`](../docs/development/browser-security.md).
