import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

const required = [
  'Cargo.toml',
  'Cargo.lock',
  'crates/application/Cargo.toml',
  'crates/application/src/context.rs',
  'crates/application/src/error.rs',
  'crates/application/src/lib.rs',
  'crates/application/src/ports/clock.rs',
  'crates/application/src/ports/mod.rs',
  'crates/domain/Cargo.toml',
  'crates/domain/src/actor.rs',
  'crates/domain/src/error.rs',
  'crates/domain/src/event.rs',
  'crates/domain/src/id.rs',
  'crates/domain/src/lib.rs',
  'crates/domain/src/time.rs',
  'crates/manager/Cargo.toml',
  'crates/manager/src/config/mod.rs',
  'crates/manager/src/config/secret.rs',
  'crates/manager/src/http/error.rs',
  'crates/manager/src/http/health.rs',
  'crates/manager/src/http/mod.rs',
  'crates/manager/src/http/request_context.rs',
  'crates/manager/src/lib.rs',
  'crates/manager/src/main.rs',
  'crates/manager/src/openapi.rs',
  'crates/manager/src/shutdown.rs',
  'crates/manager/src/telemetry.rs',
  'manager-ui/package.json',
  'manager-ui/openapi-ts.config.mjs',
  'manager-ui/svelte.config.js',
  'manager-ui/tsconfig.json',
  'manager-ui/vite.config.ts',
  'manager-ui/src/app.d.ts',
  'manager-ui/src/app.html',
  'manager-ui/src/lib/api/generated/index.ts',
  'openapi/manager-v1.json',
  'pnpm-workspace.yaml',
  'rust-toolchain.toml',
  'shell.nix',
  'tooling/generate.mjs',
];
for (const path of required)
  assert(existsSync(`${root}/${path}`), `required path missing: ${path}`);

const deferredDirectories = [
  '.github/workflows',
  'deploy',
  'manager-ui/src/routes',
  'migrations',
  'worker-image',
];
for (const path of deferredDirectories) {
  assert(!existsSync(`${root}/${path}`), `${path} belongs to a later work package`);
}

const cargo = readFileSync(`${root}/Cargo.toml`, 'utf8');
assert(
  cargo.includes('members = ["crates/application", "crates/domain", "crates/manager"]'),
  'M1.3 Cargo workspace must contain exactly the approved application, domain, and manager crates',
);
assert(cargo.includes('resolver = "3"'), 'Cargo resolver 3 is required');

for (const crate of ['application', 'domain', 'manager']) {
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
assert(!uiPackage.dependencies, 'M1.3 manager UI shell must not declare runtime dependencies');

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

console.log('M1.3 Rust crate structure and independent UI boundaries verified.');
