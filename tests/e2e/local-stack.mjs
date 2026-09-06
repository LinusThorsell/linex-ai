import { randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:net';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const composeDirectory = `${root}/deploy/compose`;
const composeFile = `${composeDirectory}/compose.yaml`;
const project = `linex-e2e-${randomBytes(6).toString('hex')}`;

function run(program, args, options = {}) {
  const result = spawnSync(program, args, {
    cwd: options.cwd ?? root,
    env: options.env ?? process.env,
    encoding: 'utf8',
    timeout: options.timeout ?? 1_200_000,
    maxBuffer: 32 * 1024 * 1024,
  });
  if (result.status !== 0) {
    throw new Error(
      `${program} ${args[0] ?? ''} failed: ${`${result.stdout}${result.stderr}`.slice(-6000)}`,
    );
  }
  return result.stdout.trim();
}

function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close(() => resolve(address.port));
    });
  });
}

async function waitFor(url) {
  const deadline = Date.now() + 300_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(3_000) });
      if (response.ok) return;
    } catch {
      // The isolated stack is still starting.
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`${url} did not become ready`);
}

const managerPort = await freePort();
const uiPort = await freePort();
const providerPort = await freePort();
const environment = {
  ...process.env,
  LINEX_HOST_UID: String(process.getuid?.() ?? 1000),
  LINEX_HOST_GID: String(process.getgid?.() ?? 1000),
  LINEX_MANAGER_PORT: String(managerPort),
  LINEX_UI_PORT: String(uiPort),
  LINEX_GITHUB_OAUTH_PORT: String(providerPort),
};
const compose = [
  'compose',
  '--project-directory',
  composeDirectory,
  '--file',
  composeFile,
  '--project-name',
  project,
];

let started = false;
try {
  run('node', ['tooling/local-stack.mjs', 'prepare'], { env: environment });
  started = true;
  run(
    'docker',
    [...compose, 'up', '--detach', '--build', 'manager', 'manager-ui', 'github-oauth-fake'],
    { env: environment },
  );
  await Promise.all([
    waitFor(`http://127.0.0.1:${managerPort}/health/ready`),
    waitFor(`http://127.0.0.1:${uiPort}/login`),
    waitFor(`http://127.0.0.1:${providerPort}/health`),
  ]);
  const browserEnvironment = {
    ...environment,
    LINEX_E2E_UI_URL: `http://127.0.0.1:${uiPort}`,
    LINEX_E2E_MANAGER_URL: `http://127.0.0.1:${managerPort}`,
    LINEX_E2E_PROVIDER_URL: `http://github-oauth.localhost:${providerPort}`,
  };
  run('corepack', ['pnpm', '--filter', '@linex/manager-ui', 'test:e2e'], {
    env: browserEnvironment,
    timeout: 300_000,
  });
  process.stdout.write('Browser-level fake GitHub OAuth flow and accessibility checks passed.\n');
} finally {
  if (started) {
    spawnSync('docker', [...compose, 'down', '--volumes', '--remove-orphans', '--timeout', '10'], {
      cwd: root,
      env: environment,
      encoding: 'utf8',
      timeout: 180_000,
    });
  }
}
