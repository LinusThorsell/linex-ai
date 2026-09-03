import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { ESLint } from 'eslint';

const root = fileURLToPath(new URL('../../', import.meta.url));
const eslint = new ESLint({ cwd: root });

async function undefinedNames(source, filePath) {
  const [result] = await eslint.lintText(source, { filePath });

  return result.messages
    .filter((message) => message.ruleId === 'no-undef')
    .map((message) => message.message.match(/^'([^']+)' is not defined\.$/)?.[1])
    .filter(Boolean)
    .sort();
}

test('ESLint globals follow SvelteKit browser and server boundaries', async () => {
  const browserUndefined = await undefinedNames(
    '<script>window.addEventListener("load", () => {}); process.cwd();</script>',
    'manager-ui/src/lib/environment-check.svelte',
  );
  assert.deepEqual(browserUndefined, ['process']);

  const serverUndefined = await undefinedNames(
    'process.cwd(); window.addEventListener("load", () => {});',
    'manager-ui/src/lib/server/environment-check.js',
  );
  assert.deepEqual(serverUndefined, ['window']);
});
