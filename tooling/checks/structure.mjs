import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

const required = [
  '.github/workflows/ci.yml',
  'Cargo.toml',
  'Cargo.lock',
  'crates/application/Cargo.toml',
  'crates/application/src/authorization.rs',
  'crates/application/src/context.rs',
  'crates/application/src/error.rs',
  'crates/application/src/lib.rs',
  'crates/application/src/ports/clock.rs',
  'crates/application/src/ports/authorization.rs',
  'crates/application/src/ports/identity.rs',
  'crates/application/src/ports/tenancy.rs',
  'crates/application/src/ports/mod.rs',
  'crates/application/src/tenancy.rs',
  'crates/domain/Cargo.toml',
  'crates/domain/src/actor.rs',
  'crates/domain/src/audit.rs',
  'crates/domain/src/authorization.rs',
  'crates/domain/src/error.rs',
  'crates/domain/src/event.rs',
  'crates/domain/src/id.rs',
  'crates/domain/src/identity.rs',
  'crates/domain/src/lib.rs',
  'crates/domain/src/time.rs',
  'crates/domain/src/tenancy.rs',
  'crates/manager/Cargo.toml',
  'crates/manager/src/database.rs',
  'crates/manager/src/auth.rs',
  'crates/manager/src/config/mod.rs',
  'crates/manager/src/config/secret.rs',
  'crates/manager/src/http/error.rs',
  'crates/manager/src/http/health.rs',
  'crates/manager/src/http/auth.rs',
  'crates/manager/src/http/browser_security.rs',
  'crates/manager/src/http/browser_session.rs',
  'crates/manager/src/http/conditional.rs',
  'crates/manager/src/http/mod.rs',
  'crates/manager/src/http/request_context.rs',
  'crates/manager/src/http/organizations.rs',
  'crates/manager/src/http/project_roles.rs',
  'crates/manager/src/lib.rs',
  'crates/manager/src/main.rs',
  'crates/manager/src/openapi.rs',
  'crates/manager/src/shutdown.rs',
  'crates/manager/src/telemetry.rs',
  'crates/manager/tests/browser_session_http_contract.rs',
  'crates/manager/tests/openapi_contract.rs',
  'crates/persistence-postgres/Cargo.toml',
  'crates/persistence-postgres/src/lib.rs',
  'crates/persistence-postgres/src/options.rs',
  'crates/persistence-postgres/src/migrations.rs',
  'crates/persistence-postgres/src/context.rs',
  'crates/persistence-postgres/src/compatibility.rs',
  'crates/persistence-postgres/src/authorization.rs',
  'crates/persistence-postgres/src/error.rs',
  'crates/persistence-postgres/src/identity.rs',
  'crates/persistence-postgres/src/oauth.rs',
  'crates/persistence-postgres/src/pool.rs',
  'crates/persistence-postgres/src/rate_limit.rs',
  'crates/persistence-postgres/src/session.rs',
  'crates/persistence-postgres/src/tenancy.rs',
  'crates/persistence-postgres/src/tests.rs',
  'crates/provider-github/Cargo.toml',
  'crates/provider-github/src/lib.rs',
  'crates/provider-github/src/oauth.rs',
  'crates/provider-github/tests/oauth_contract.rs',
  'migrations/00000000000001_identity_tenant_foundation.sql',
  'migrations/00000000000002_rls_context_and_runtime_grants.sql',
  'migrations/00000000000003_github_oauth_identity.sql',
  'migrations/00000000000004_server_side_sessions.sql',
  'migrations/00000000000005_retain_session_rotation_lineage.sql',
  'migrations/00000000000006_organization_membership_administration.sql',
  'migrations/00000000000007_project_roles_authorization_kernel.sql',
  'deploy/compose/compose.yaml',
  'deploy/compose/compose.smoke.yaml',
  'docs/adr/0007-local-s3-development-service.md',
  'docs/adr/0011-m2-2-independent-review-remediation.md',
  'docs/adr/0012-m2-3-organization-membership-administration.md',
  'docs/adr/0013-manager-ui-shadcn-svelte-design-system.md',
  'docs/adr/0014-project-roles-and-authorization-kernel.md',
  'tests/integration/postgres.mjs',
  'tests/compose/harness.mjs',
  'tests/compose/failure-contract.mjs',
  'tests/e2e/local-stack.mjs',
  'manager-ui/package.json',
  'manager-ui/components.json',
  'manager-ui/openapi-ts.config.mjs',
  'manager-ui/playwright.config.ts',
  'manager-ui/svelte.config.js',
  'manager-ui/tsconfig.json',
  'manager-ui/vite.config.ts',
  'manager-ui/src/app.d.ts',
  'manager-ui/src/app.html',
  'manager-ui/src/hooks.server.ts',
  'manager-ui/src/hooks.ts',
  'manager-ui/src/lib/api/browser-session.ts',
  'manager-ui/src/lib/api/client.ts',
  'manager-ui/src/lib/api/organizations.ts',
  'manager-ui/src/lib/api/generated/index.ts',
  'manager-ui/src/lib/components/OrganizationSwitcher.svelte',
  'manager-ui/src/lib/components/SessionSignOut.svelte',
  'manager-ui/src/lib/components/AdminContextBanner.svelte',
  'manager-ui/src/lib/components/ApiFeedback.svelte',
  'manager-ui/src/lib/components/LoadingCard.svelte',
  'manager-ui/src/lib/utils.ts',
  'manager-ui/src/routes/layout.css',
  'manager-ui/src/routes/admin/organizations/+page.svelte',
  'manager-ui/src/routes/admin/organizations/[organization_id]/+page.svelte',
  'manager-ui/src/routes/organizations/+page.svelte',
  'manager-ui/src/routes/organizations/[organization_id]/+page.svelte',
  'openapi/manager-v1.json',
  'pnpm-workspace.yaml',
  'rust-toolchain.toml',
  'shell.nix',
  'tooling/generate.mjs',
  'tooling/local-stack.mjs',
  'tests/repository/browser-security-policy.test.mjs',
  'tests/repository/built-ui-security.test.mjs',
];
for (const path of required)
  assert(existsSync(`${root}/${path}`), `required path missing: ${path}`);

const deferredDirectories = ['worker-image'];
for (const path of deferredDirectories) {
  assert(!existsSync(`${root}/${path}`), `${path} belongs to a later work package`);
}

const cargo = readFileSync(`${root}/Cargo.toml`, 'utf8');
assert(
  cargo.includes(
    'members = ["crates/application", "crates/domain", "crates/manager", "crates/persistence-postgres", "crates/provider-github", "crates/provider-plane"]',
  ),
  'M2.5 Cargo workspace must contain exactly the approved application, domain, manager, persistence, and GitHub-provider crates',
);
assert(cargo.includes('resolver = "3"'), 'Cargo resolver 3 is required');

for (const crate of [
  'application',
  'domain',
  'manager',
  'persistence-postgres',
  'provider-github',
  'provider-plane',
]) {
  const manifest = readFileSync(`${root}/crates/${crate}/Cargo.toml`, 'utf8');
  assert(manifest.includes('edition.workspace = true'), `${crate} must inherit the Rust edition`);
  assert(manifest.includes('rust-version.workspace = true'), `${crate} must inherit rust-version`);
  assert(manifest.includes('[lints]\nworkspace = true'), `${crate} must inherit workspace lints`);
  assert(manifest.includes('publish = false'), `${crate} must not be published`);
}

const tsconfig = JSON.parse(readFileSync(`${root}/manager-ui/tsconfig.json`, 'utf8'));
assert(tsconfig.compilerOptions.strict === true, 'manager UI TypeScript must be strict');

const uiPackage = JSON.parse(readFileSync(`${root}/manager-ui/package.json`, 'utf8'));
assert(uiPackage.devDependencies?.['@sveltejs/adapter-node'], 'adapter-node is required');
assert(uiPackage.devDependencies?.svelte?.startsWith('5.'), 'Svelte 5 is required');
assert(!uiPackage.dependencies, 'M2.5 manager UI must not declare runtime dependencies');

const forbiddenDatabasePackages = new Set([
  '@neondatabase/serverless',
  'better-sqlite3',
  'mysql',
  'mysql2',
  'pg',
  'postgres',
  'sqlite3',
]);
for (const section of ['dependencies', 'devDependencies', 'optionalDependencies']) {
  for (const name of Object.keys(uiPackage[section] ?? {})) {
    assert(!forbiddenDatabasePackages.has(name), `UI must not depend on database package ${name}`);
  }
}

const shadcnConfig = JSON.parse(readFileSync(`${root}/manager-ui/components.json`, 'utf8'));
assert(shadcnConfig.style === 'nova', 'Manager UI must use the approved shadcn-svelte style');
assert(
  shadcnConfig.tailwind?.css === 'src/routes/layout.css',
  'shadcn-svelte must use the Manager UI root stylesheet',
);
assert(
  shadcnConfig.aliases?.ui === '$lib/components/ui',
  'shadcn-svelte UI components must stay under the controlled $lib alias',
);
assert(shadcnConfig.iconLibrary === 'lucide', 'Manager UI must use the approved Lucide icon set');

const viteConfig = readFileSync(`${root}/manager-ui/vite.config.ts`, 'utf8');
assert(viteConfig.includes("from '@tailwindcss/vite'"), 'Manager UI lacks Tailwind Vite support');
assert(
  viteConfig.includes('tailwindcss()'),
  'Manager UI does not install the Tailwind Vite plugin',
);
const uiStyles = readFileSync(`${root}/manager-ui/src/routes/layout.css`, 'utf8');
for (const requiredImport of [
  "@import 'tailwindcss'",
  "@import 'shadcn-svelte/tailwind.css'",
  "@import '@fontsource-variable/inter'",
]) {
  assert(uiStyles.includes(requiredImport), `Manager UI stylesheet lacks ${requiredImport}`);
}

function nestedFiles(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = `${directory}/${entry.name}`;
    return entry.isDirectory() ? nestedFiles(path) : [path];
  });
}

const authoredUiFiles = [
  ...nestedFiles(`${root}/manager-ui/src/routes`),
  ...nestedFiles(`${root}/manager-ui/src/lib/components`),
].filter((path) => path.endsWith('.svelte') && !path.includes('/components/ui/'));
for (const path of authoredUiFiles) {
  const source = readFileSync(path, 'utf8');
  const relativePath = path.slice(root.length + 1);
  assert(!/<style(?:\s|>)/.test(source), `${relativePath} must use the shared design system`);
  for (const element of ['button', 'input', 'select', 'textarea', 'table']) {
    assert(
      !new RegExp(`<${element}(?:\\s|>)`).test(source),
      `${relativePath} contains a handwritten <${element}> instead of a shadcn-svelte primitive`,
    );
  }
}

console.log('M2.5 infrastructure, Rust crate structure, and independent UI boundaries verified.');
