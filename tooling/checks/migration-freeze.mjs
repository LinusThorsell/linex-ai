import { createHash } from 'node:crypto';
import { lstatSync, readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(fileURLToPath(new URL('../../', import.meta.url)));
const migrationsDirectory = join(root, 'migrations');
const executableMigratorPath = join(root, 'crates/persistence-postgres/src/migrations.rs');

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
  '00000000000009_plane_connections.sql':
    '14cd89254342d777c4f13d1661c565097ba369fcc6363f71461aa237fa87b9feeb7442cdd0346a7c25cf9259eea0cf66',
  '00000000000010_github_app_connections.sql':
    '3d7a9f99a06f47474b5df1fd9881502d452609823c23b7aacc49b40fd643f2ae576566e3ca016451889613baa6735bb2',
  '00000000000011_github_webhook_admission.sql':
    '52c7ae0fb7f7847f87d7fb489904511af0e1111705d73a0e8f35ad2da4ab58244ab3b2d00d086222c7bf0be9c1fe1414',
  '00000000000012_project_mappings_lifecycle.sql':
    'e58fdb37248d256d3011b63f901826f47d3d508632030b5c7d0789adb578249f561ba11135a77a80d15051f28b16fe6b',
  '00000000000013_immutable_project_settings.sql':
    '4c6fbdaef59f3260b5385fba9b565d3991c51ba2175263128f4991fd35da0368bc4e16ad45dac6ce420af1b70dba3342',
  '00000000000014_project_setup_readiness.sql':
    'fb399bb7fcdeeff1297f96039ca2b1d1b58d7f7580222b18097c6e9ece05cf4edaaf52ebca969d758ea996c5e3cc0229',
  '00000000000015_task_execution_foundation.sql':
    'cf1fdbece6fe38cf6d7fc730178dbf22f35feac95a87180f8a79aad3c922650a732bfe06ef6d70325ea5a6b24297f728',
  '00000000000016_shared_provider_deliveries.sql':
    '7b60d4266159f472edffc5c5c6f035a1f700a55e4e3135bd501822e5496c63cb660653b1fd7d736225a4fca0d2ba3b70',
  '00000000000017_plane_delivery_ingestion.sql':
    '9f53b35596b15e3e24dd293b7beca8ee5f8869663dbe3370bbc2b20d415c4323bf49b509a8b7cbb5f8df657acc0b1340',
  '00000000000018_task_transition_intents.sql':
    '03c74522a50ea092b492737c2b8f73c39152026d0132b28c47b2dc976e6ef3a71005038c73fc3b06987ae8c70ae93992',
  '00000000000019_durable_task_jobs.sql':
    'e3d9b47ad202523ea4d3310ed0be0df7a176578c7f3ef53a088b03b48aa0d0231dc0d1ce8d74e97b90fef98f5b2c802a',
  '00000000000020_transactional_provider_outbox.sql':
    '688dc91101c19e57743e6e7c0c7f0290aaa5c4ef71402e7bd1eba2e3a5efeb08f0afb2120521a789c329e278f3c2906e',
  '00000000000021_task_read_metadata.sql':
    'b521fd15f19d73d1ea12c8f1795d0412f55fd77df49877f023bda8f327f982c74368ffbd5a58ccad00b2c7780eb0a48f',
  '00000000000022_merge_effect_routing.sql':
    '0ec395868f24b628a0a931719a4e993e4da46b3fe93eb0ee6fd02ac50a59676bb2d54dd6039076e9ad63f263d3c3ac90',
  '00000000000023_leased_git_effect_recovery.sql':
    '3be28f609983784fef8486ae9953158d243af5d1fd4d6f367a1f974104eaad65a2adcd3412600cfb2246f7fdf2d3ce78',
  '00000000000024_credential_key_lifecycle.sql':
    '525c96f6ccee9bde648f63c91dac72b22ae9c6c245df6a5d03b791a24b03adceee0e3ff230feee3830bb6ba866004fa9',
  '00000000000025_codex_credentials.sql':
    '40d624aa47550e2a523cfc4fb94303577ddddb3003964ce61238ffb91b0310a13e821d7e2cb12544e783dca9b6c77889',
  '00000000000026_codex_execution_credentials.sql':
    'db5e4803af267951ca2b509b77f7bbb71a8b109cd98fc822bd5f124e5f8092a53e5c937795c7e62e307a949fa592b79a',
  '00000000000027_github_installation_discovery.sql':
    '3bfea34030876ede4e8085dd709c4d828472c5b22964004adbeaa023547c178e2549739f92a6cd4892cb39055118cdee',
  '00000000000028_project_secret_registry.sql':
    'ecb17d48370a3de2d4e70cc75a278bf2a71281af3062a62aeeb0b1e44f9c95756a7d9b0b43d8bd0a150d44c751792b27',
  '00000000000029_oci_credential_check.sql':
    '4b2ef6d888579426e0bb34481154065657b1f91717ec6aa6558c3c71e8a1e987d99eac5364413cd191c326642f39bf4a',
});

const lastFrozenVersion = Object.keys(FROZEN_MIGRATIONS).length;

export const FROZEN_EXECUTABLE_BINDINGS = Object.freeze(
  Object.fromEntries(
    Object.keys(FROZEN_MIGRATIONS).map((name, index) => {
      const version = index + 1;
      return [
        version,
        Object.freeze({
          constant: `MIGRATION_${version}`,
          include: `../../../migrations/${name}`,
          name,
        }),
      ];
    }),
  ),
);

function fail(detail) {
  throw new Error(
    `Migration baseline 1-${lastFrozenVersion} is frozen: ${detail}. ` +
      `Do not edit, rename, remove, or replace a frozen migration; add a new forward migration numbered ${lastFrozenVersion + 1} or later.`,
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
    if (
      version !== null &&
      version >= 1 &&
      version <= lastFrozenVersion &&
      !frozenNames.has(entry.name)
    ) {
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

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/gu, '\\$&');
}

export function validateExecutableMigrator(source) {
  const functionStart = source.indexOf('pub(crate) fn embedded_migrator()');
  const functionEnd = source.indexOf('\n}\n\n/// Explicit migration workflow', functionStart);
  if (functionStart < 0 || functionEnd < 0) {
    fail('the executable embedded_migrator definition is missing or has an unreviewed shape');
  }
  const executable = source.slice(functionStart, functionEnd + 2);
  const rawCalls = executable.match(/\bMigration::new\s*\(/gu) ?? [];
  const parsedCalls = [
    ...executable.matchAll(
      /Migration::new\(\s*(\d+)\s*,[\s\S]*?MigrationType::(\w+)\s*,\s*([^,\n]+?)\s*,\s*(true|false)\s*,?\s*\)/gu,
    ),
  ];
  if (rawCalls.length !== parsedCalls.length) {
    fail('an executable migration binding uses an unreviewed inline or alternate shape');
  }

  const bindings = new Map();
  for (const match of parsedCalls) {
    const version = Number.parseInt(match[1], 10);
    if (bindings.has(version)) fail(`executable migrator binds version ${version} more than once`);
    bindings.set(version, {
      source: match[3].trim(),
      type: match[2],
    });
  }

  for (const [versionText, expected] of Object.entries(FROZEN_EXECUTABLE_BINDINGS)) {
    const version = Number.parseInt(versionText, 10);
    const declaration = new RegExp(
      `const\\s+${escapeRegExp(expected.constant)}\\s*:\\s*&str\\s*=\\s*include_str!\\(\\s*"${escapeRegExp(expected.include)}"\\s*\\)\\s*;`,
      'gu',
    );
    if ([...source.matchAll(declaration)].length !== 1) {
      fail(
        `frozen version ${version} must embed exactly ${expected.include} as ${expected.constant}`,
      );
    }
    const binding = bindings.get(version);
    if (binding?.type !== 'Simple' || binding.source !== `${expected.constant}.into_sql_str()`) {
      fail(
        `executable version ${version} must bind ${expected.constant} from ${expected.name} as a simple migration`,
      );
    }
  }
}

export function checkRepositoryMigrations({
  directory = migrationsDirectory,
  migratorPath = executableMigratorPath,
} = {}) {
  const directoryEntries = readdirSync(directory, { withFileTypes: true });
  for (const entry of directoryEntries) {
    const migrationLike = entry.name.endsWith('.sql') || /^\d{14}/u.test(entry.name);
    if (migrationLike && (!entry.isFile() || !lstatSync(join(directory, entry.name)).isFile())) {
      fail(`migration-like entry ${entry.name} is not a regular file`);
    }
  }
  const entries = directoryEntries
    .filter((entry) => entry.isFile() && entry.name.endsWith('.sql'))
    .map((entry) => ({
      bytes: readFileSync(join(directory, entry.name)),
      name: entry.name,
    }));
  validateFrozenMigrations(entries);
  validateExecutableMigrator(readFileSync(migratorPath, 'utf8'));
}

const invokedDirectly = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (invokedDirectly) {
  checkRepositoryMigrations();
  console.log(
    `${relative(root, migrationsDirectory)}/ migrations 1-${lastFrozenVersion} and their executable Rust bindings match the frozen manifest.`,
  );
}
