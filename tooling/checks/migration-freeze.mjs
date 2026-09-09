import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('../../', import.meta.url)));
const migrationsDirectory = join(root, 'migrations');

export const FROZEN_MIGRATIONS = Object.freeze({
  '00000000000001_identity_tenant_foundation.sql':
    '127611e3d2c0f085ab380de5c00c1ab8c1cbb937754026b951e09b441e7ce7c56220f439707f27f99c4df2f85c8e2efb',
  '00000000000002_rls_context_and_runtime_grants.sql':
    '9d86200c98bae16e33737c87d1fbace0c10202b31ef9fdb9259cd482a69edef356b96e0f91b13dbd1b1f3937141ca924',
  '00000000000003_github_oauth_identity.sql':
    '228df0179c7877702b0a99e8c59f3dd402da6f3660d8b2af12b5bf36a2ffe6dad502d375710a170c9032581927346a4e',
  '00000000000004_server_side_sessions.sql':
    'b0a34003aebf1b85c18e1e9cefa55bccc4d9e3a98c2735fe9d468f79647ce5d7c035ad85930c122ec84f40c754a2f3c5',
  '00000000000005_retain_session_rotation_lineage.sql':
    'd93e0d369bcee0cf829a85536ef61d5e0bdd2e20ceece19b36309453f421a9cf66fcd1466c48051406fea59a58125675',
  '00000000000006_organization_membership_administration.sql':
    'fdf9fcd6c29334c7ac29aa8210f431a2f50c54b0751f5c8197edd951bc4716ffb3edc41f9e903da57520e9d224a4cf3e',
  '00000000000007_project_roles_authorization_kernel.sql':
    '6aa1e5a8ca16e96321a10eaa02435b9faf350d97b48a28b726f4f0cbb8a854c4a35cb7440c115b8a21e4b8906abe74ec',
  '00000000000008_tenant_rls_safe_projections.sql':
    '7b908264e2d2c2992e8e33f17af216506236dd566c67248a63ab54197a8ca70192266397d2eea1c78b5381743be225dc',
});

function fail(detail) {
  throw new Error(
    `Migration baseline 1-8 is frozen: ${detail}. ` +
      'Do not edit, rename, remove, or replace a frozen migration; add a new forward migration numbered 9 or later.',
  );
}

function migrationVersion(name) {
  const match = name.match(/^(\d{14}).*\.sql$/u);
  return match ? Number.parseInt(match[1], 10) : null;
}

export function validateFrozenMigrations(entries) {
  const byName = new Map();
  const frozenNames = new Set(Object.keys(FROZEN_MIGRATIONS));
  for (const entry of entries) {
    if (byName.has(entry.name)) fail(`duplicate migration entry ${entry.name}`);
    byName.set(entry.name, entry.bytes);

    const version = migrationVersion(entry.name);
    if (version !== null && version >= 1 && version <= 8 && !frozenNames.has(entry.name)) {
      fail(`unexpected filename ${entry.name} occupies frozen version ${version}`);
    }
  }
  for (const [name, expected] of Object.entries(FROZEN_MIGRATIONS)) {
    const bytes = byName.get(name);
    if (bytes === undefined) fail(`required file ${name} is missing or renamed`);
    const actual = createHash('sha384').update(bytes).digest('hex');
    if (actual !== expected) fail(`raw SHA-384 mismatch for ${name}`);
  }
}

export function checkRepositoryMigrations() {
  const entries = readdirSync(migrationsDirectory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.sql'))
    .map((entry) => ({
      bytes: readFileSync(join(migrationsDirectory, entry.name)),
      name: entry.name,
    }));
  validateFrozenMigrations(entries);
}

const invokedDirectly = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (invokedDirectly) {
  checkRepositoryMigrations();
  console.log(
    `${relative(root, migrationsDirectory)}/ migrations 1-8 match the frozen SHA-384 manifest.`,
  );
}
