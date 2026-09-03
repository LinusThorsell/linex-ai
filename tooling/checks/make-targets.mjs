import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const makefile = readFileSync(`${root}/Makefile`, 'utf8');
const required = [
  'dev',
  'stop',
  'test',
  'test-unit',
  'test-integration',
  'test-e2e',
  'lint',
  'fmt',
  'generate',
  'migrate',
  'compose-smoke',
  'test-walking-skeleton',
];
const deferred = new Map([
  ['dev', 'M1.5'],
  ['stop', 'M1.5'],
  ['test-integration', 'M1.4'],
  ['test-e2e', 'M1.5'],
  ['generate', 'M1.3'],
  ['migrate', 'M1.4'],
  ['compose-smoke', 'M1.5'],
  ['test-walking-skeleton', 'M4.7'],
]);

for (const target of required) {
  if (!new RegExp(`^${target}:`, 'm').test(makefile))
    throw new Error(`required target missing: ${target}`);
}

if (/^\t@?(?:true|:)\s*$/m.test(makefile)) {
  throw new Error('Makefile contains a misleading successful no-op recipe');
}

for (const [target, owner] of deferred) {
  const result = spawnSync('make', ['--no-print-directory', target], {
    cwd: root,
    encoding: 'utf8',
  });
  const output = `${result.stdout}${result.stderr}`;
  if (result.status === 0) throw new Error(`${target} must fail until ${owner}`);
  if (!output.includes(`${target} is not available in M1.2`) || !output.includes(owner)) {
    throw new Error(`${target} did not explain its M1.2 status and owner: ${output.trim()}`);
  }
}

console.log('Required Make targets exist; every deferred target fails with an owning milestone.');
