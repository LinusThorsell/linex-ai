import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateWorkflowSource } from './compose-policy.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const workflows = join(root, '.github/workflows');
const pins = JSON.parse(readFileSync(join(root, 'tooling/pins.json'), 'utf8'));
const names = readdirSync(workflows).filter(
  (name) => name.endsWith('.yml') || name.endsWith('.yaml'),
);
if (names.length === 0) throw new Error('no GitHub Actions workflow is defined');

const expectedLocalCommands = [
  'make check-versions fmt-check',
  'make lint check-targets',
  'make test-unit',
  'make generate-check build-ui',
  'make test-integration',
  'make test-walking-skeleton',
  'make compose-smoke',
  'make compose-smoke-failure',
  'make test-e2e',
  'make check-license',
  'make check-secrets',
];

function actionSteps(source) {
  const lines = source.split('\n');
  const steps = [];
  for (let index = 0; index < lines.length; index += 1) {
    const match = lines[index].match(/^(\s*)(?:-\s*)?uses:\s*([^\s#]+)(?:\s+#.*)?$/);
    if (!match) continue;
    const indentation = match[1].length;
    let end = index + 1;
    while (end < lines.length) {
      const next = lines[end];
      if (next.trim()) {
        const nextIndentation = next.match(/^\s*/)[0].length;
        if (nextIndentation <= indentation) break;
      }
      end += 1;
    }
    steps.push({ reference: match[2], source: lines.slice(index, end).join('\n') });
  }
  return steps;
}

export function validateWorkflowPolicy(source, name, policyPins = pins) {
  validateWorkflowSource(source, name);
  const expectedNixPath = `nixpkgs=https://github.com/NixOS/nixpkgs/archive/${policyPins.nixpkgs.revision}.tar.gz`;
  if (!source.includes(`  NIX_PATH: ${expectedNixPath}\n`)) {
    throw new Error(`${name} must resolve the Nix build shell from the recorded Nixpkgs revision`);
  }
  if (
    [...source.matchAll(/^permissions\s*:/gm)].length !== 1 ||
    !/^permissions:\n {2}contents: read\n(?:\n|$)/m.test(source)
  ) {
    throw new Error(`${name} must declare top-level contents: read permissions`);
  }
  const jobsIndex = source.indexOf('\njobs:\n');
  if (jobsIndex < 0) throw new Error(`${name} has no jobs block`);
  const jobsSource = source.slice(jobsIndex + '\njobs:\n'.length);
  if (/^ {4}permissions\s*:/m.test(jobsSource)) {
    throw new Error(`${name} must not override permissions at job level`);
  }
  if (!/cancel-in-progress:\s*true/.test(source)) {
    throw new Error(`${name} lacks concurrency cancellation`);
  }
  if (/\b(?:actions\/cache|upload-artifact|download-artifact)@/.test(source)) {
    throw new Error(`${name} must not add a CI cache or artifact transfer in M1.5`);
  }
  if (/\b(?:docker\s+(?:push|login)|git\s+push|gh\s+pr)/.test(source)) {
    throw new Error(`${name} contains a publishing or PR mutation command`);
  }
  const jobs = jobsSource.split(/^ {2}[a-z][a-z0-9_-]*:\s*$/m).slice(1);
  if (jobs.length === 0 || jobs.some((job) => !/timeout-minutes:\s*\d+/.test(job))) {
    throw new Error(`${name} has a job without an explicit timeout`);
  }

  const approvedActions = new Map(
    Object.values(policyPins.githubActions).map((action) => [
      action.source.replace('https://github.com/', ''),
      action,
    ]),
  );
  for (const step of actionSteps(source)) {
    const separator = step.reference.lastIndexOf('@');
    const actionName = step.reference.slice(0, separator);
    const commit = step.reference.slice(separator + 1);
    const approved = approvedActions.get(actionName);
    if (!approved) throw new Error(`${name} uses unrecorded action ${actionName}`);
    if (commit !== approved.commit) {
      throw new Error(`${name} does not use the recorded commit for ${approved.source}`);
    }
    if (
      actionName === 'actions/checkout' &&
      !/^\s*persist-credentials:\s*false\s*$/m.test(step.source)
    ) {
      throw new Error(`${name} checkout must disable credential persistence`);
    }
  }

  for (const command of expectedLocalCommands) {
    if (!source.includes(`nix-shell --run '${command}'`)) {
      throw new Error(`${name} does not invoke documented local command: ${command}`);
    }
  }
  for (const match of source.matchAll(/^\s*- run:\s*(.+)$/gm)) {
    if (!/^nix-shell --run 'make [a-z0-9 -]+'$/.test(match[1])) {
      throw new Error(`${name} bypasses the documented Nix/Make workflow: ${match[1]}`);
    }
  }
}

for (const name of names) {
  const source = readFileSync(join(workflows, name), 'utf8');
  validateWorkflowPolicy(source, name);
}

console.log(
  'GitHub Actions pins, permissions, timeouts, concurrency, and fork-safety policy passed.',
);
