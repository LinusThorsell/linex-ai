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

async function ruleMessages(source, filePath, ruleId) {
  const [result] = await eslint.lintText(source, { filePath });
  return result.messages.filter((message) => message.ruleId === ruleId);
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

test('generated client keeps all lint rules except its generator-owned explicit-any output', async () => {
  const source = 'export const generatedValue: any = 1;';
  const rule = '@typescript-eslint/no-explicit-any';

  assert.equal(
    (await ruleMessages(source, 'manager-ui/src/lib/api/generated/lint-check.ts', rule)).length,
    0,
  );
  assert.equal(
    (await ruleMessages(source, 'manager-ui/src/lib/api/handwritten-lint-check.ts', rule)).length,
    1,
  );
});

test('generic registry Button alone may delegate internal route resolution to callers', async () => {
  const source = '<script lang="ts">let href = "/";</script><a {href}>Go</a>';
  const rule = 'svelte/no-navigation-without-resolve';

  assert.equal(
    (await ruleMessages(source, 'manager-ui/src/lib/components/ui/button/button.svelte', rule))
      .length,
    0,
  );
  assert.equal(
    (await ruleMessages(source, 'manager-ui/src/lib/components/another-link.svelte', rule)).length,
    1,
  );
});
