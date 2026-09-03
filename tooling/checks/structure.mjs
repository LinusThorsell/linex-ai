import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

const required = [
  'Cargo.toml',
  'Cargo.lock',
  'manager-ui/package.json',
  'manager-ui/svelte.config.js',
  'manager-ui/tsconfig.json',
  'manager-ui/vite.config.ts',
  'manager-ui/src/app.d.ts',
  'manager-ui/src/app.html',
  'pnpm-workspace.yaml',
  'rust-toolchain.toml',
  'shell.nix',
];
for (const path of required)
  assert(existsSync(`${root}/${path}`), `required path missing: ${path}`);

const deferredDirectories = [
  '.github/workflows',
  'crates',
  'deploy',
  'manager-ui/src/routes',
  'migrations',
  'worker-image',
];
for (const path of deferredDirectories) {
  assert(!existsSync(`${root}/${path}`), `${path} belongs to a later work package`);
}

const cargo = readFileSync(`${root}/Cargo.toml`, 'utf8');
assert(/members\s*=\s*\[\s*\]/.test(cargo), 'M1.1 Cargo workspace must have no product members');
assert(cargo.includes('resolver = "3"'), 'Cargo resolver 3 is required');

const tsconfig = JSON.parse(readFileSync(`${root}/manager-ui/tsconfig.json`, 'utf8'));
assert(tsconfig.compilerOptions.strict === true, 'manager UI TypeScript must be strict');

const uiPackage = JSON.parse(readFileSync(`${root}/manager-ui/package.json`, 'utf8'));
assert(uiPackage.devDependencies?.['@sveltejs/adapter-node'], 'adapter-node is required');
assert(uiPackage.devDependencies?.svelte?.startsWith('5.'), 'Svelte 5 is required');
assert(!uiPackage.dependencies, 'M1.1 manager UI must not declare runtime dependencies');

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

console.log('M1.1 repository and independent UI boundaries verified.');
