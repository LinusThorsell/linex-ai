import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

test('secret-bearing types expose no Display or serialization implementation', () => {
  const source = readFileSync(`${root}/crates/manager/src/config/secret.rs`, 'utf8');
  for (const type of ['SecretText', 'SecretBytes']) {
    assert.doesNotMatch(source, new RegExp(`impl\\s+(?:fmt::)?Display\\s+for\\s+${type}`));
    assert.doesNotMatch(source, new RegExp(`impl(?:<[^>]+>)?\\s+Serialize\\s+for\\s+${type}`));
  }
  assert.match(source, /\.field\("value", &"<redacted>"\)/);
});

test('every generated TypeScript file is marked generated and contains no LINEX settings', () => {
  const directory = `${root}/manager-ui/src/lib/api/generated`;
  const files = [];
  function collect(path) {
    for (const entry of readdirSync(path, { withFileTypes: true })) {
      const child = join(path, entry.name);
      if (entry.isDirectory()) collect(child);
      else files.push(child);
    }
  }
  collect(directory);
  assert.ok(files.length > 0);
  for (const file of files) {
    const source = readFileSync(file, 'utf8');
    assert.match(source, /^\/\/ Generated from openapi\/manager-v1\.json\. Do not edit\./);
    assert.doesNotMatch(source, /LINEX_[A-Z0-9_]+/);
  }
});
