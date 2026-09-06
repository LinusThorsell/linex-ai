import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const makefile = readFileSync(`${root}/Makefile`, 'utf8');
const managerUiPackage = JSON.parse(readFileSync(`${root}/manager-ui/package.json`, 'utf8'));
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
  'generate-check',
  'migrate',
  'compose-smoke',
  'compose-smoke-failure',
  'test-walking-skeleton',
];
const deferred = new Map([['test-walking-skeleton', 'M4.7']]);

for (const target of required) {
  if (!new RegExp(`^${target}:`, 'm').test(makefile))
    throw new Error(`required target missing: ${target}`);
}

if (!/^generate:\n\tnode tooling\/generate\.mjs --write$/m.test(makefile)) {
  throw new Error('generate must run the deterministic write workflow');
}
if (!/^generate-check:\n\tnode tooling\/generate\.mjs --check$/m.test(makefile)) {
  throw new Error('generate-check must run the read-only drift workflow');
}
if (!/^test-integration:\n\tnode tests\/integration\/postgres\.mjs$/m.test(makefile)) {
  throw new Error('test-integration must run the PostgreSQL M1.4 harness');
}
if (!/^migrate:\n\tcargo run --locked -p linex-manager -- migrate$/m.test(makefile)) {
  throw new Error('migrate must invoke the explicit Manager migration command');
}
if (managerUiPackage.scripts?.['test:e2e'] !== 'svelte-kit sync && playwright test') {
  throw new Error('test:e2e must generate fresh SvelteKit metadata before Playwright');
}
for (const [target, script] of [
  ['dev', 'node tooling/local-stack.mjs dev'],
  ['stop', 'node tooling/local-stack.mjs stop'],
  ['reset-local', 'node tooling/local-stack.mjs reset'],
  ['test-e2e', 'node tests/e2e/local-stack.mjs'],
  ['compose-smoke', 'node tests/compose/harness.mjs'],
  ['compose-smoke-failure', 'node tests/compose/failure-contract.mjs'],
]) {
  if (!new RegExp(`^${target}:\\n\\t${script.replaceAll('.', '\\.')}$`, 'm').test(makefile)) {
    throw new Error(`${target} must invoke its real M1.5 workflow`);
  }
}

if (/^\t@?(?:true|:)\s*$/m.test(makefile)) {
  throw new Error('Makefile contains a misleading successful no-op recipe');
}

for (const [target, owner] of deferred) {
  const recipe = `${target}:\n\tnode tooling/deferred-target.mjs ${target} ${owner}`;
  if (!makefile.includes(recipe)) throw new Error(`${target} must fail through its ${owner} gate`);
  const result = spawnSync('make', ['--no-print-directory', target], {
    cwd: root,
    encoding: 'utf8',
  });
  const output = `${result.stdout}${result.stderr}`;
  if (result.status === 0) throw new Error(`${target} must fail until ${owner}`);
  if (!output.includes(`${target} is not available in M1.5`) || !output.includes(owner)) {
    throw new Error(`${target} did not explain its M1.5 status and owner: ${output.trim()}`);
  }
}

console.log('Make targets are exact; the walking skeleton fails with its owning milestone.');
