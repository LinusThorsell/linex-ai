import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

for (const check of [
  'manifest-pins',
  'license',
  'env-example',
  'structure',
  'rust-boundaries',
  'compose-policy',
  'workflow-policy',
]) {
  test(`${check} repository policy`, () => {
    const result = spawnSync('node', [`tooling/checks/${check}.mjs`], {
      cwd: root,
      encoding: 'utf8',
    });
    if (result.status !== 0) {
      throw new Error(`${result.stdout}${result.stderr}`.trim());
    }
  });
}
