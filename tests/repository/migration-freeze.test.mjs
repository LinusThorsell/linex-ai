import assert from 'node:assert/strict';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  FROZEN_MIGRATIONS,
  checkRepositoryMigrations,
  validateExecutableMigrator,
  validateFrozenMigrations,
} from '../../tooling/checks/migration-freeze.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));

function canonicalEntries() {
  return Object.keys(FROZEN_MIGRATIONS).map((name) => ({
    bytes: readFileSync(join(root, 'migrations', name)),
    name,
  }));
}

const actionable = /frozen.*add a new forward migration numbered 30 or later/is;

test('repository migrations 1-29 match the frozen raw-byte manifest', () => {
  assert.doesNotThrow(checkRepositoryMigrations);
});

test('freeze rejects a one-byte content mutation', () => {
  const entries = canonicalEntries();
  entries[2] = { ...entries[2], bytes: Buffer.concat([entries[2].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
});

test('freeze rejects rename, version substitution, and removal', () => {
  const renamed = canonicalEntries();
  renamed[3] = { ...renamed[3], name: '00000000000004_renamed.sql' };
  assert.throws(() => validateFrozenMigrations(renamed), actionable);

  const substituted = canonicalEntries();
  substituted[5] = { ...substituted[5], bytes: substituted[6].bytes };
  assert.throws(() => validateFrozenMigrations(substituted), actionable);

  assert.throws(() => validateFrozenMigrations(canonicalEntries().slice(1)), actionable);
});

test('freeze rejects a duplicate frozen version under another filename', () => {
  const entries = canonicalEntries();
  entries.push({
    bytes: entries[2].bytes,
    name: '00000000000003_duplicate.sql',
  });
  assert.throws(() => validateFrozenMigrations(entries), actionable);
});

test('freeze rejects malformed aliases and duplicate manifest entries', () => {
  const aliased = canonicalEntries();
  aliased.push({
    bytes: aliased[2].bytes,
    name: '00000000000003-copy.sql',
  });
  assert.throws(() => validateFrozenMigrations(aliased), actionable);

  const duplicated = canonicalEntries();
  duplicated.push({ ...duplicated[2] });
  assert.throws(() => validateFrozenMigrations(duplicated), actionable);
});

test('repository freeze rejects a real filesystem symlink alias', (context) => {
  const directory = mkdtempSync(join(tmpdir(), 'linex-migration-freeze-'));
  context.after(() => rmSync(directory, { force: true, recursive: true }));
  for (const name of Object.keys(FROZEN_MIGRATIONS)) {
    copyFileSync(join(root, 'migrations', name), join(directory, name));
  }
  symlinkSync(
    '00000000000003_github_oauth_identity.sql',
    join(directory, '00000000000003_duplicate.sql'),
  );
  assert.throws(() => checkRepositoryMigrations({ directory }), actionable);
});

test('freeze binds each version to its exact embedded migration source', () => {
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.doesNotThrow(() => validateExecutableMigrator(source));

  const swapped = source
    .replace('MIGRATION_3.into_sql_str()', 'MIGRATION_SWAP.into_sql_str()')
    .replace('MIGRATION_4.into_sql_str()', 'MIGRATION_3.into_sql_str()')
    .replace('MIGRATION_SWAP.into_sql_str()', 'MIGRATION_4.into_sql_str()');
  assert.throws(() => validateExecutableMigrator(swapped), actionable);

  const alternate = source.replace(
    '../../../migrations/00000000000003_github_oauth_identity.sql',
    '../../../migrations/00000000000030_forward_only.sql',
  );
  assert.throws(() => validateExecutableMigrator(alternate), actionable);

  const inline = source.replace('MIGRATION_3.into_sql_str()', '"SELECT 1;".into_sql_str()');
  assert.throws(() => validateExecutableMigrator(inline), actionable);
});

test('freeze permits a new forward migration numbered 30 or later', () => {
  assert.doesNotThrow(() =>
    validateFrozenMigrations([
      ...canonicalEntries(),
      { bytes: Buffer.from('SELECT 1;\n'), name: '00000000000030_forward_only.sql' },
    ]),
  );
});

test('completed M3.2 migration 9 is frozen independently of M2R', () => {
  const entries = canonicalEntries();
  entries[8] = { ...entries[8], bytes: Buffer.concat([entries[8].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
});

test('completed M3.3 migrations 10 and 11 retain their exact bytes and bindings', () => {
  for (const index of [9, 10]) {
    const entries = canonicalEntries();
    entries[index] = {
      ...entries[index],
      bytes: Buffer.concat([entries[index].bytes, Buffer.from(' ')]),
    };
    assert.throws(() => validateFrozenMigrations(entries), actionable);
  }
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_11.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M3.4 migration 12 retains exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  entries[11] = { ...entries[11], bytes: Buffer.concat([entries[11].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_12.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('accepted M3.5 migration 13 retains exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  entries[12] = { ...entries[12], bytes: Buffer.concat([entries[12].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_13.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M3.6 migration 14 retains exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  entries[13] = { ...entries[13], bytes: Buffer.concat([entries[13].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_14.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M4.1 migration 15 retains exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  entries[14] = { ...entries[14], bytes: Buffer.concat([entries[14].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_15.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('M4.1 review migration 16 retains exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  entries[15] = { ...entries[15], bytes: Buffer.concat([entries[15].bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_16.into_sql_str()', '"SELECT 1;".into_sql_str()'),
      ),
    actionable,
  );
});

test('M4.2 migration 17 retains exact bytes, filename and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[16];
  assert.throws(
    () =>
      validateFrozenMigrations([...entries, { ...migration, name: '00000000000017_alias.sql' }]),
    actionable,
  );
  entries[16] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_17.into_sql_str()', 'MIGRATION_16.into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M4.3 migration 18 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[17];
  entries[17] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_18.into_sql_str()', 'MIGRATION_17.into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M4.4 migration 19 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[18];
  entries[18] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_19.into_sql_str()', 'MIGRATION_18.into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M4.5 migration 20 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[19];
  entries[19] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_20.into_sql_str()', 'MIGRATION_19.into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M4.6 migration 21 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[20];
  entries[20] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_21.into_sql_str()', 'MIGRATION_20.into_sql_str()'),
      ),
    actionable,
  );
});

test('M4.7 migration 22 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[21];
  entries[21] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_22.into_sql_str()', 'MIGRATION_21.into_sql_str()'),
      ),
    actionable,
  );
});

test('completed M5.5 migration 29 retains its exact bytes and executable binding', () => {
  const entries = canonicalEntries();
  const migration = entries[28];
  entries[28] = { ...migration, bytes: Buffer.concat([migration.bytes, Buffer.from(' ')]) };
  assert.throws(() => validateFrozenMigrations(entries), actionable);
  const source = readFileSync(join(root, 'crates/persistence-postgres/src/migrations.rs'), 'utf8');
  assert.throws(
    () =>
      validateExecutableMigrator(
        source.replace('MIGRATION_29.into_sql_str()', 'MIGRATION_28.into_sql_str()'),
      ),
    actionable,
  );
});
