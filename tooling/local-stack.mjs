import { randomBytes } from 'node:crypto';
import { chmodSync, lstatSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline/promises';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const composeDir = join(root, 'deploy/compose');
const composeFile = join(composeDir, 'compose.yaml');
const localDir = join(root, '.local/compose');
const secretDir = join(localDir, 'secrets');
const pins = JSON.parse(readFileSync(join(root, 'tooling/pins.json'), 'utf8'));
const expectedCompose = pins.tools.dockerCompose.version;
const defaultProject = 'linex-dev';
const developmentEdgeEnvironment = {
  LINEX_COMPOSE_EDGE_SUBNET: '172.30.0.0/24',
  LINEX_COMPOSE_EDGE_PROXY_IPV4: '172.30.0.10',
  LINEX_COMPOSE_EDGE_PROXY_CIDR: '172.30.0.10/32',
};

function fail(message) {
  throw new Error(message);
}

function credentialValues() {
  const values = [];
  try {
    for (const name of [
      'postgres_operator_password',
      'postgres_migration_password',
      'postgres_runtime_password',
      's3_access_key',
      's3_secret_key',
      'github_oauth_client_secret',
    ]) {
      values.push(readFileSync(join(secretDir, name), 'utf8').trimEnd());
    }
  } catch {
    // The secret directory is intentionally absent before first setup.
  }
  return values.filter(Boolean);
}

function redact(output) {
  let safe = output;
  for (const value of credentialValues()) safe = safe.replaceAll(value, '[REDACTED]');
  return safe;
}

function run(program, args, options = {}) {
  const result = spawnSync(program, args, {
    cwd: options.cwd ?? root,
    encoding: 'utf8',
    env: options.env ?? process.env,
    input: options.input,
    timeout: options.timeout ?? 900_000,
    maxBuffer: 64 * 1024 * 1024,
  });
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  if (!options.quiet && output) process.stdout.write(redact(output));
  if (result.status !== 0) {
    const cause = result.error?.message ?? `exit status ${result.status}`;
    fail(`${program} ${args[0] ?? ''} failed (${cause})`);
  }
  return result.stdout.trim();
}

function composeEnvironment(extra = {}) {
  return {
    ...process.env,
    LINEX_HOST_UID: String(process.getuid?.() ?? 1000),
    LINEX_HOST_GID: String(process.getgid?.() ?? 1000),
    ...developmentEdgeEnvironment,
    ...extra,
  };
}

function composeArgs(project = defaultProject, extraFiles = []) {
  return [
    'compose',
    '--project-directory',
    composeDir,
    '--file',
    composeFile,
    ...extraFiles.flatMap((file) => ['--file', file]),
    '--project-name',
    project,
  ];
}

function verifyPrerequisites() {
  const version = run('docker', ['compose', 'version', '--short'], { quiet: true }).replace(
    /^v/,
    '',
  );
  if (version !== expectedCompose) {
    fail(`Docker Compose ${expectedCompose} is required; found ${version || 'unknown'}`);
  }
  run('docker', ['info', '--format', '{{.ServerVersion}}'], { quiet: true, timeout: 30_000 });
}

function validateSecret(path) {
  const info = lstatSync(path);
  if (!info.isFile() || info.isSymbolicLink()) fail(`${path} must be a regular non-symlink file`);
  if ((info.mode & 0o077) !== 0) fail(`${path} must not be accessible by group or other users`);
  if (info.size < 16 || info.size > 4096) fail(`${path} has an invalid bounded size`);
}

function createSecret(name, value) {
  const path = join(secretDir, name);
  try {
    writeFileSync(path, Buffer.isBuffer(value) ? value : `${value}\n`, { mode: 0o600, flag: 'wx' });
  } catch (error) {
    if (error.code !== 'EEXIST') throw error;
  }
  chmodSync(path, 0o600);
  validateSecret(path);
}

function ensureSecrets() {
  for (const directory of [
    join(root, 'node_modules'),
    join(root, 'target'),
    join(root, 'manager-ui/node_modules'),
    join(root, 'manager-ui/.svelte-kit'),
  ]) {
    mkdirSync(directory, { recursive: true, mode: 0o700 });
  }
  mkdirSync(secretDir, { recursive: true, mode: 0o700 });
  chmodSync(localDir, 0o700);
  chmodSync(secretDir, 0o700);
  createSecret('postgres_operator_password', `operator_${randomBytes(24).toString('hex')}`);
  createSecret('postgres_migration_password', `migration_${randomBytes(24).toString('hex')}`);
  createSecret('postgres_runtime_password', `runtime_${randomBytes(24).toString('hex')}`);
  createSecret('s3_access_key', `LINEXLOCAL${randomBytes(8).toString('hex').toUpperCase()}`);
  createSecret('s3_secret_key', randomBytes(36).toString('base64url'));
  createSecret('github_oauth_client_secret', `oauth_${randomBytes(32).toString('base64url')}`);
  createSecret('encryption_active_key', randomBytes(32));

  const migration = readFileSync(join(secretDir, 'postgres_migration_password'), 'utf8').trimEnd();
  const runtime = readFileSync(join(secretDir, 'postgres_runtime_password'), 'utf8').trimEnd();
  createSecret(
    'database_runtime_url',
    `postgresql://linex_local_manager:${runtime}@postgres:5432/linex_local?sslmode=disable`,
  );
  createSecret(
    'database_migration_url',
    `postgresql://linex_local_migrator:${migration}@postgres:5432/linex_local?sslmode=disable`,
  );
}

function render(project = defaultProject, extraFiles = []) {
  run('docker', [...composeArgs(project, extraFiles), 'config', '--quiet'], {
    env: composeEnvironment(),
  });
}

function profileArgs() {
  const requested = (process.env.PROFILES ?? '')
    .split(',')
    .map((value) => value.trim())
    .filter(Boolean);
  for (const profile of requested) {
    if (profile !== 'proxy') fail(`unsupported local Compose profile: ${profile}`);
  }
  return requested.flatMap((profile) => ['--profile', profile]);
}

function inspectLocalService(service) {
  const identifier = run('docker', [...composeArgs(), 'ps', '--all', '--quiet', service], {
    env: composeEnvironment(),
    quiet: true,
  });
  if (!identifier) fail(`${service} has no Compose container`);
  return JSON.parse(run('docker', ['inspect', identifier], { quiet: true }))[0];
}

async function waitForLocalStack() {
  const oneShots = ['postgres-bootstrap', 'manager-migrate', 'object-store-init'];
  const longRunning = [
    'postgres',
    'manager',
    'manager-ui',
    'object-store',
    'fake-plane',
    'fake-github',
    'fake-hetzner',
    'fake-codex',
    'github-oauth-fake',
  ];
  if ((process.env.PROFILES ?? '').split(',').includes('proxy')) longRunning.push('traefik');
  const deadline = Date.now() + 300_000;
  while (Date.now() < deadline) {
    let ready = true;
    for (const service of oneShots) {
      const state = inspectLocalService(service).State;
      if (state.Status === 'exited' && state.ExitCode !== 0) {
        fail(`${service} failed with exit ${state.ExitCode}`);
      }
      if (state.Status !== 'exited') ready = false;
    }
    for (const service of longRunning) {
      const state = inspectLocalService(service).State;
      if (['dead', 'exited'].includes(state.Status)) fail(`${service} stopped during startup`);
      if (state.Status !== 'running' || (state.Health && state.Health.Status !== 'healthy')) {
        ready = false;
      }
    }
    if (ready) return;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  fail('local stack did not become healthy within 300 seconds');
}

async function dev() {
  verifyPrerequisites();
  render();
  ensureSecrets();
  const profiles = profileArgs();
  if (profiles.length === 0) {
    run('docker', [...composeArgs(), 'stop', '--timeout', '15', 'traefik'], {
      env: composeEnvironment(),
    });
  }
  run('docker', [...composeArgs(), ...profiles, 'up', '--detach', '--build'], {
    env: composeEnvironment(),
    timeout: 1_200_000,
  });
  await waitForLocalStack();
  console.log('Linex local stack is ready.');
  console.log(`Manager: http://127.0.0.1:${process.env.LINEX_MANAGER_PORT ?? '8080'}`);
  console.log(`Manager UI/HMR: http://127.0.0.1:${process.env.LINEX_UI_PORT ?? '5173'}`);
  if ((process.env.PROFILES ?? '').split(',').includes('proxy')) {
    console.log(`Proxy parity: http://127.0.0.1:${process.env.LINEX_PROXY_PORT ?? '8088'}`);
  }
  console.log('Logs: docker compose -f deploy/compose/compose.yaml -p linex-dev logs -f');
}

function stop() {
  verifyPrerequisites();
  run('docker', [...composeArgs(), '--profile', 'proxy', 'stop', '--timeout', '15'], {
    env: composeEnvironment(),
  });
  console.log(
    'Linex local containers are stopped; project volumes and local credentials are preserved.',
  );
}

async function confirmedReset() {
  if (process.env.CONFIRM === 'reset-linex-dev') return true;
  if (!process.stdin.isTTY) return false;
  const prompt = createInterface({ input: process.stdin, output: process.stdout });
  const answer = await prompt.question(
    'Type "reset linex-dev" to remove only Linex local containers, networks, volumes, and generated credentials: ',
  );
  prompt.close();
  return answer === 'reset linex-dev';
}

async function resetLocal() {
  if (process.env.LINEX_COMPOSE_PROJECT && process.env.LINEX_COMPOSE_PROJECT !== defaultProject) {
    fail('reset-local refuses a project override');
  }
  if (!(await confirmedReset()))
    fail('reset-local confirmation did not match; nothing was removed');
  verifyPrerequisites();
  run(
    'docker',
    [
      ...composeArgs(),
      '--profile',
      'proxy',
      'down',
      '--volumes',
      '--remove-orphans',
      '--timeout',
      '15',
    ],
    {
      env: composeEnvironment(),
    },
  );
  const expected = resolve(root, '.local/compose');
  if (resolve(localDir) !== expected || !expected.startsWith(`${resolve(root)}/`)) {
    fail('refusing to remove an unexpected local credential directory');
  }
  rmSync(expected, { recursive: true, force: true });
  console.log(
    'Removed only the linex-dev Compose project data and its generated local credentials.',
  );
}

const command = process.argv[2];
if (command === 'dev') await dev();
else if (command === 'stop') stop();
else if (command === 'reset') await resetLocal();
else if (command === 'prepare') ensureSecrets();
else if (command === 'config') render();
else fail('expected command dev, stop, reset, prepare, or config');
