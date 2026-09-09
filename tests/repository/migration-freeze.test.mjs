import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  FROZEN_MIGRATIONS,
  checkRepositoryMigrations,
  validateFrozenMigrations,
} from '../../tooling/checks/migration-freeze.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));

function canonicalEntries() {
  return Object.keys(FROZEN_MIGRATIONS).map((name) => ({
    bytes: readFileSync(join(root, 'migrations', name)),
    name,
  }));
}

const actionable = /frozen.*add a new forward migration numbered 9 or later/is;

test('repository migrations 1-8 match the frozen raw-byte manifest', () => {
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

test('freeze permits a new forward migration numbered 9 or later', () => {
  assert.doesNotThrow(() =>
    validateFrozenMigrations([
      ...canonicalEntries(),
      { bytes: Buffer.from('SELECT 1;\n'), name: '00000000000009_forward_only.sql' },
    ]),
  );
});
