import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { assertByteIdentical, spawnFailureDetail } from '../../tooling/generate.mjs';

test('generation drift detection is read-only and fails on byte changes', () => {
  const directory = mkdtempSync(join(tmpdir(), 'linex-generation-test-'));
  try {
    const generated = join(directory, 'generated.json');
    const checked = join(directory, 'checked.json');
    writeFileSync(generated, '{"stable":true}\n');
    writeFileSync(checked, '{"stable":false}\n');
    const checkedBefore = readFileSync(checked);

    assert.throws(
      () => assertByteIdentical(generated, checked, 'synthetic artifact'),
      /differs byte-for-byte/,
    );
    assert.deepEqual(readFileSync(checked), checkedBefore);
  } finally {
    rmSync(directory, { force: true, recursive: true });
  }
});

test('generator command failures report a missing executable without masking it', () => {
  const result = spawnSync('linex-command-that-does-not-exist', [], { encoding: 'utf8' });

  assert.equal(result.status, null);
  assert.equal(result.stderr, undefined);
  assert.match(spawnFailureDetail(result), /ENOENT|not found/i);
});
