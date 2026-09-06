import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  validateComposeSource,
  validateWorkflowSource,
} from '../../tooling/checks/compose-policy.mjs';
import { validateWorkflowPolicy } from '../../tooling/checks/workflow-policy.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));
const canonicalWorkflow = readFileSync(`${root}/.github/workflows/ci.yml`, 'utf8');

for (const check of ['compose-policy', 'workflow-policy']) {
  test(`${check} accepts the canonical repository`, () => {
    const result = spawnSync('node', [`tooling/checks/${check}.mjs`], {
      cwd: root,
      encoding: 'utf8',
    });
    if (result.status !== 0) throw new Error(`${result.stdout}${result.stderr}`.trim());
  });
}

for (const [name, fixture] of [
  ['floating image', 'services:\n  bad:\n    image: example.invalid/image:latest\n'],
  ['privileged container', 'services:\n  bad:\n    privileged: true\n'],
  ['host networking', 'services:\n  bad:\n    network_mode: host\n'],
  [
    'Docker socket',
    'services:\n  bad:\n    volumes: [/var/run/docker.sock:/var/run/docker.sock]\n',
  ],
  ['public S3 policy', 'services:\n  bad:\n    command: mc anonymous set public local/bucket\n'],
  [
    'production fake selection',
    'environment:\n  LINEX_ENVIRONMENT: production\n  LINEX_PROVIDER: fake-plane\n',
  ],
  ['wildcard published port', 'services:\n  bad:\n    ports:\n      - "8080:8080"\n'],
  [
    'Manager migration credential',
    'services:\n  manager:\n    environment:\n      LINEX_DATABASE_MIGRATION_URL_FILE: /run/secrets/migration\n  next:\n    image: linex/next:test\n',
  ],
]) {
  test(`Compose policy rejects ${name}`, () => {
    if (!assertThrows(() => validateComposeSource(fixture, name))) {
      throw new Error(`${name} fixture was not rejected`);
    }
  });
}

for (const [name, fixture] of [
  ['unpinned action', 'steps:\n  - uses: actions/checkout@v6\n'],
  ['pull_request_target', 'on:\n  pull_request_target:\n'],
  ['repository secret', 'run: echo ${{ secrets.PRODUCTION_TOKEN }}\n'],
  ['bracket-notation repository secret', 'run: echo ${{ secrets["PRODUCTION_TOKEN"] }}\n'],
  [
    'quoted action key',
    'steps:\n  - "uses": example/unsafe@1111111111111111111111111111111111111111\n',
  ],
  ['quoted permissions key', 'jobs:\n  unsafe:\n    "permissions": write-all\n'],
]) {
  test(`workflow policy rejects ${name}`, () => {
    if (!assertThrows(() => validateWorkflowSource(fixture, name))) {
      throw new Error(`${name} fixture was not rejected`);
    }
  });
}

for (const [name, workflow, message] of [
  [
    'missing pinned Nix build shell',
    canonicalWorkflow.replace(/^ {2}NIX_PATH:.*\n/m, ''),
    /must resolve the Nix build shell from the recorded Nixpkgs revision/,
  ],
  [
    'job-level write permission',
    canonicalWorkflow.replace(
      '  format:\n',
      '  format:\n    permissions:\n      contents: write\n',
    ),
    /must not override permissions at job level/,
  ],
  [
    'additional top-level write permission',
    canonicalWorkflow.replace(
      'permissions:\n  contents: read\n',
      'permissions:\n  contents: read\n  id-token: write\n',
    ),
    /must declare top-level contents: read permissions/,
  ],
  [
    'unrecorded full-SHA action',
    canonicalWorkflow.replace(
      /actions\/checkout@[0-9a-f]{40}/,
      'example/unsafe@1111111111111111111111111111111111111111',
    ),
    /uses unrecorded action example\/unsafe/,
  ],
  [
    'checkout credential persistence',
    canonicalWorkflow.replace('persist-credentials: false', 'persist-credentials: true'),
    /checkout must disable credential persistence/,
  ],
  [
    'bracket-notation secret in complete workflow',
    canonicalWorkflow.replace(
      "  COREPACK_ENABLE_DOWNLOAD_PROMPT: '0'\n",
      '  COREPACK_ENABLE_DOWNLOAD_PROMPT: \'0\'\n  UNSAFE: ${{ secrets["PRODUCTION_TOKEN"] }}\n',
    ),
    /consumes repository secrets/,
  ],
]) {
  test(`complete workflow policy rejects ${name}`, () => {
    assertRejectsWith(() => validateWorkflowPolicy(workflow, name, pins), message);
  });
}

function assertThrows(operation) {
  try {
    operation();
    return false;
  } catch {
    return true;
  }
}

function assertRejectsWith(operation, expected) {
  try {
    operation();
  } catch (error) {
    if (!expected.test(error.message)) {
      throw new Error(`unexpected rejection for ${error.message}`, { cause: error });
    }
    return;
  }
  throw new Error(`policy accepted workflow that should match ${expected}`);
}
