import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const result = spawnSync('node', ['tests/compose/harness.mjs'], {
  cwd: root,
  encoding: 'utf8',
  env: { ...process.env, LINEX_SMOKE_INJECT_FAILURE: 'canary-file' },
  timeout: 1_800_000,
  maxBuffer: 64 * 1024 * 1024,
});
const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;

if (result.error) throw result.error;
if (result.status === 0) throw new Error('bounded Compose failure unexpectedly succeeded');
for (const expected of [
  'bounded injected smoke failure after persistence verification',
  'generated file synthetic-canary-leak.txt exposed a synthetic credential canary',
]) {
  if (!output.includes(expected)) {
    throw new Error(`bounded Compose failure omitted required evidence: ${expected}`);
  }
}
for (const forbidden of [
  'smoke and cleanup both failed',
  'exact Compose cleanup failed',
  'Compose smoke leaked containers',
  'Compose smoke leaked networks',
  'Compose smoke leaked volumes',
]) {
  if (output.includes(forbidden)) {
    throw new Error(`bounded Compose failure did not clean up exactly: ${forbidden}`);
  }
}

console.log('Bounded Compose failure detected the canary file and cleaned its exact project.');
