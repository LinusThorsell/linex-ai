import { randomBytes } from 'node:crypto';
import {
  appendFileSync,
  cpSync,
  lstatSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import net, { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const temporary = mkdtempSync(join(tmpdir(), 'linex-m16-compose-'));
const workspace = join(temporary, 'repository');
const suffix = randomBytes(6).toString('hex');
const project = `linex-smoke-${suffix}`;
const composeDir = join(workspace, 'deploy/compose');
const composeFile = join(composeDir, 'compose.yaml');
const smokeFile = join(composeDir, 'compose.smoke.yaml');
const canaries = [];
let edgeSubnet;
let edgeProxyIpv4;
let edgeProxyCidr;
let edgeProbeNetwork;
let cleanupStarted = false;
let workspaceCopied = false;

function fail(message) {
  throw new Error(message);
}

function assert(condition, message) {
  if (!condition) fail(message);
}

function redact(output) {
  let safe = output;
  for (const value of canaries) safe = safe.replaceAll(value, '[REDACTED]');
  return safe;
}

function assertNoCanary(output, context) {
  if (canaries.some((value) => output.includes(value))) {
    fail(`${context} exposed a synthetic credential canary`);
  }
}

function run(program, args, options = {}) {
  const result = spawnSync(program, args, {
    cwd: options.cwd ?? workspace,
    encoding: 'utf8',
    env: options.env ?? process.env,
    input: options.input,
    timeout: options.timeout ?? 900_000,
    maxBuffer: 64 * 1024 * 1024,
  });
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  assertNoCanary(output, `${program} ${args[0] ?? ''}`);
  if (result.status !== 0) {
    const detail = options.sensitive ? '' : `: ${redact(output).trim().slice(-6000)}`;
    fail(`${program} ${args[0] ?? ''} failed${detail}`);
  }
  return result.stdout.trim();
}

function ipv4Range(cidr) {
  const [address, prefixSource] = cidr.split('/');
  const octets = address?.split('.').map(Number);
  const prefix = Number(prefixSource);
  if (
    octets?.length !== 4 ||
    octets.some((octet) => !Number.isInteger(octet) || octet < 0 || octet > 255) ||
    !Number.isInteger(prefix) ||
    prefix < 0 ||
    prefix > 32
  ) {
    return undefined;
  }
  const addressValue = octets.reduce((value, octet) => value * 256 + octet, 0);
  const blockSize = 2 ** (32 - prefix);
  const start = Math.floor(addressValue / blockSize) * blockSize;
  return { start, end: start + blockSize - 1 };
}

function overlaps(left, right) {
  return left.start <= right.end && right.start <= left.end;
}

function selectSmokeEdgeNetwork() {
  const identifiers = run('docker', ['network', 'ls', '--quiet'], { cwd: sourceRoot })
    .split(/\s+/)
    .filter(Boolean);
  const networks = identifiers.length
    ? JSON.parse(run('docker', ['network', 'inspect', ...identifiers], { cwd: sourceRoot }))
    : [];
  const occupied = networks.flatMap((network) =>
    (network.IPAM?.Config ?? []).map((config) => ipv4Range(config.Subnet ?? '')).filter(Boolean),
  );
  const candidates = [];
  for (let second = 240; second <= 255; second += 1) {
    for (let third = 0; third <= 255; third += 1) candidates.push(`10.${second}.${third}`);
  }
  for (let second = 20; second <= 31; second += 1) {
    for (let third = 0; third <= 255; third += 1) candidates.push(`172.${second}.${third}`);
  }
  for (let third = 128; third <= 255; third += 1) candidates.push(`192.168.${third}`);

  const start = Number.parseInt(suffix.slice(0, 8), 16) % (16 * 256);
  for (let offset = 0; offset < candidates.length; offset += 1) {
    const base = candidates[(start + offset) % candidates.length];
    const subnet = `${base}.0/24`;
    if (subnet === '172.30.0.0/24') continue;
    const range = ipv4Range(subnet);
    if (occupied.some((current) => overlaps(range, current))) continue;

    edgeProbeNetwork = `${project}-edge-probe`;
    const probe = spawnSync(
      'docker',
      [
        'network',
        'create',
        '--driver',
        'bridge',
        '--subnet',
        subnet,
        '--label',
        `linex.smoke.probe=${project}`,
        edgeProbeNetwork,
      ],
      { cwd: sourceRoot, encoding: 'utf8', timeout: 30_000, maxBuffer: 1024 * 1024 },
    );
    const output = `${probe.stdout ?? ''}${probe.stderr ?? ''}`;
    assertNoCanary(output, 'edge-network allocation probe');
    if (probe.status === 0) {
      run('docker', ['network', 'rm', edgeProbeNetwork], { cwd: sourceRoot, timeout: 30_000 });
      edgeProbeNetwork = undefined;
      return { subnet, proxyIpv4: `${base}.10`, proxyCidr: `${base}.10/32` };
    }
    edgeProbeNetwork = undefined;
    if (/overlap|address space|pool request/i.test(output)) continue;
    fail(`edge-network allocation probe failed: ${redact(output).trim().slice(-2000)}`);
  }
  fail('no collision-free private /24 is available for the Compose smoke edge network');
}

function composeArgs(extra = []) {
  return [
    'compose',
    '--project-directory',
    composeDir,
    '--file',
    composeFile,
    '--file',
    smokeFile,
    '--project-name',
    project,
    ...extra,
  ];
}

function compose(extra, options = {}) {
  return run('docker', composeArgs(extra), { ...options, env: options.env ?? smokeEnvironment });
}

function includeInCopy(source) {
  const path = relative(sourceRoot, source);
  if (!path) return true;
  const segments = path.split('/');
  return !segments.some((segment) =>
    [
      '.git',
      '.cache',
      '.local',
      'node_modules',
      'target',
      '.svelte-kit',
      'build',
      'coverage',
    ].includes(segment),
  );
}

async function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close(() => resolve(address.port));
    });
  });
}

const managerPort = await freePort();
const uiPort = await freePort();
const proxyPort = await freePort();
const githubOAuthPort = await freePort();
const smokeEnvironment = {
  ...process.env,
  LINEX_HOST_UID: String(process.getuid?.() ?? 1000),
  LINEX_HOST_GID: String(process.getgid?.() ?? 1000),
  LINEX_MANAGER_PORT: String(managerPort),
  LINEX_UI_PORT: String(uiPort),
  LINEX_PROXY_PORT: String(proxyPort),
  LINEX_GITHUB_OAUTH_PORT: String(githubOAuthPort),
};

async function waitFor(url, expectedStatus = 200, timeout = 120_000, headers = {}) {
  const deadline = Date.now() + timeout;
  let last = 'no response';
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url, { headers, signal: AbortSignal.timeout(3_000) });
      last = `${response.status} ${await response.text()}`;
      if (response.status === expectedStatus) return;
    } catch (error) {
      last = error.message;
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  fail(`${url} did not return ${expectedStatus}: ${redact(last)}`);
}

function serviceContainer(service) {
  const identifier = compose(['ps', '--all', '--quiet', service]);
  assert(identifier, `${service} has no Compose container`);
  return identifier;
}

function inspectService(service) {
  return JSON.parse(run('docker', ['inspect', serviceContainer(service)]))[0];
}

function inspectProjectNetwork(purpose) {
  const identifier = run(
    'docker',
    [
      'network',
      'ls',
      '--quiet',
      '--filter',
      `label=com.docker.compose.project=${project}`,
      '--filter',
      `label=com.docker.compose.network=${purpose}`,
    ],
    { cwd: sourceRoot },
  );
  assert(identifier && !identifier.includes('\n'), `${purpose} network is not unique`);
  return JSON.parse(run('docker', ['network', 'inspect', identifier], { cwd: sourceRoot }))[0];
}

function assertOneShot(service) {
  const state = inspectService(service).State;
  assert(
    state.Status === 'exited' && state.ExitCode === 0,
    `${service} did not complete successfully`,
  );
}

function assertRunningHealthy(service) {
  const state = inspectService(service).State;
  assert(state.Status === 'running', `${service} is not running`);
  assert(!state.Health || state.Health.Status === 'healthy', `${service} is not healthy`);
}

async function waitForStack() {
  const oneShots = [
    'postgres-bootstrap',
    'manager-migrate',
    'object-store-init',
    'postgres-contract',
    'object-roundtrip',
    'stack-probe',
  ];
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
  const deadline = Date.now() + 300_000;
  while (Date.now() < deadline) {
    let ready = true;
    for (const service of oneShots) {
      const state = inspectService(service).State;
      if (state.Status === 'exited' && state.ExitCode !== 0) {
        fail(`${service} failed with exit ${state.ExitCode}`);
      }
      if (state.Status !== 'exited') ready = false;
    }
    for (const service of longRunning) {
      const state = inspectService(service).State;
      if (state.Status === 'exited' || state.Status === 'dead') {
        fail(`${service} stopped before the stack became ready`);
      }
      if (state.Status !== 'running' || (state.Health && state.Health.Status !== 'healthy')) {
        ready = false;
      }
    }
    if (ready) return;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  fail(
    'Compose stack did not reach its complete healthy/one-shot-success state within 300 seconds',
  );
}

function assertLoopbackPort(service, containerPort) {
  const bindings = inspectService(service).HostConfig.PortBindings?.[`${containerPort}/tcp`] ?? [];
  assert(bindings.length === 1, `${service} must publish exactly one ${containerPort} binding`);
  assert(
    bindings[0].HostIp === '127.0.0.1',
    `${service} port ${containerPort} is not loopback-only`,
  );
}

function assertNoPublishedPorts(service) {
  const bindings = inspectService(service).HostConfig.PortBindings;
  assert(
    !bindings || Object.keys(bindings).length === 0,
    `${service} unexpectedly publishes a port`,
  );
}

function composeLogs() {
  return compose(['--profile', 'proxy', 'logs', '--no-color'], { timeout: 120_000 });
}

function loadCanaries() {
  const encryptionKey = readFileSync(
    join(workspace, '.local/compose/secrets/encryption_active_key'),
  );
  assert(encryptionKey.length === 32, 'local encryption key must contain exactly 32 binary bytes');
  canaries.push(
    encryptionKey.toString('hex'),
    encryptionKey.toString('base64'),
    encryptionKey.toString('base64url'),
  );
  for (const name of [
    'postgres_operator_password',
    'postgres_migration_password',
    'postgres_runtime_password',
    's3_access_key',
    's3_secret_key',
    'github_oauth_client_secret',
  ]) {
    const value = readFileSync(join(workspace, '.local/compose/secrets', name), 'utf8').trimEnd();
    assert(value.length >= 16, `${name} was not generated`);
    canaries.push(value);
  }
}

function postgres(sql) {
  return compose(
    [
      'exec',
      '-T',
      'postgres',
      'psql',
      '-X',
      '-tA',
      '-v',
      'ON_ERROR_STOP=1',
      '-U',
      'linex_local_operator',
      '-d',
      'linex_local',
    ],
    { input: sql, sensitive: true },
  );
}

function managerStartCount() {
  return (compose(['logs', '--no-color', 'manager']).match(/manager_starting/g) ?? []).length;
}

async function waitForManagerRestart(previous) {
  const deadline = Date.now() + 120_000;
  while (Date.now() < deadline) {
    if (managerStartCount() > previous) {
      await waitFor(`http://127.0.0.1:${managerPort}/health/ready`);
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  fail('Manager source change did not trigger a hot-reload restart');
}

async function openHmrSocket(token) {
  return new Promise((resolve, reject) => {
    const websocketKey = randomBytes(16).toString('base64');
    const socket = net.createConnection({ host: '127.0.0.1', port: uiPort });
    const timeout = setTimeout(() => {
      socket.destroy();
      reject(new Error('Vite HMR WebSocket handshake timed out'));
    }, 10_000);
    socket.once('error', reject);
    socket.once('connect', () => {
      socket.write(
        `GET /?token=${encodeURIComponent(token)} HTTP/1.1\r\nHost: 127.0.0.1:${uiPort}\r\nOrigin: http://127.0.0.1:${uiPort}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ${websocketKey}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: vite-hmr\r\n\r\n`,
      );
    });
    socket.once('data', (data) => {
      clearTimeout(timeout);
      if (!data.toString('utf8').startsWith('HTTP/1.1 101')) {
        socket.destroy();
        reject(new Error(`Vite HMR handshake failed: ${data.toString('utf8').slice(0, 120)}`));
        return;
      }
      resolve(socket);
    });
  });
}

async function assertHmrUpdate() {
  const client = await fetch(`http://127.0.0.1:${uiPort}/@vite/client`).then((response) =>
    response.text(),
  );
  const token = client.match(/const wsToken = "([A-Za-z0-9_-]+)";/)?.[1];
  assert(token, 'Vite client did not publish its scoped HMR token');
  const socket = await openHmrSocket(token);
  try {
    const update = new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error('Vite emitted no HMR update')), 15_000);
      socket.once('data', (data) => {
        clearTimeout(timeout);
        resolve(data);
      });
    });
    appendFileSync(join(workspace, 'manager-ui/src/app.html'), '\n');
    const frame = await update;
    assert(frame.length > 2, 'Vite HMR frame was empty');
  } finally {
    socket.destroy();
  }
}

function assertNoCanariesOutsideSecrets(directory) {
  for (const entry of readdirSync(directory)) {
    const path = join(directory, entry);
    const relativePath = relative(workspace, path);
    if (relativePath.startsWith('.local/compose/secrets')) continue;
    const info = lstatSync(path);
    if (info.isDirectory()) assertNoCanariesOutsideSecrets(path);
    else if (info.isFile() && info.size <= 2 * 1024 * 1024) {
      assertNoCanary(readFileSync(path).toString('utf8'), `generated file ${relativePath}`);
    }
  }
}

function assertNoProjectResources() {
  for (const [kind, args] of [
    [
      'containers',
      [
        'container',
        'ls',
        '--all',
        '--quiet',
        '--filter',
        `label=com.docker.compose.project=${project}`,
      ],
    ],
    [
      'networks',
      ['network', 'ls', '--quiet', '--filter', `label=com.docker.compose.project=${project}`],
    ],
    [
      'volumes',
      ['volume', 'ls', '--quiet', '--filter', `label=com.docker.compose.project=${project}`],
    ],
  ]) {
    const remaining = run('docker', args, { cwd: sourceRoot });
    assert(!remaining, `Compose smoke leaked ${kind}: ${remaining}`);
  }
}

function cleanup() {
  if (cleanupStarted) return;
  cleanupStarted = true;
  if (edgeProbeNetwork) {
    const probeCleanup = spawnSync('docker', ['network', 'rm', edgeProbeNetwork], {
      cwd: sourceRoot,
      encoding: 'utf8',
      timeout: 30_000,
      maxBuffer: 1024 * 1024,
    });
    const probeOutput = `${probeCleanup.stdout ?? ''}${probeCleanup.stderr ?? ''}`;
    assertNoCanary(probeOutput, 'edge-network allocation probe cleanup');
    if (probeCleanup.status !== 0 && !/No such network/i.test(probeOutput)) {
      fail(`edge-network allocation probe cleanup failed: ${redact(probeOutput).trim()}`);
    }
    edgeProbeNetwork = undefined;
  }
  if (workspaceCopied) {
    const result = spawnSync(
      'docker',
      composeArgs([
        '--profile',
        'proxy',
        'down',
        '--volumes',
        '--remove-orphans',
        '--timeout',
        '10',
      ]),
      {
        cwd: workspace,
        encoding: 'utf8',
        env: smokeEnvironment,
        timeout: 180_000,
        maxBuffer: 32 * 1024 * 1024,
      },
    );
    const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
    assertNoCanary(output, 'Compose cleanup');
    if (result.status !== 0) {
      fail(`exact Compose cleanup failed: ${redact(output).trim().slice(-4000)}`);
    }
  }
  assertNoProjectResources();
  rmSync(temporary, { recursive: true, force: true });
}

for (const signal of ['SIGINT', 'SIGTERM']) {
  process.once(signal, () => {
    try {
      cleanup();
    } finally {
      process.exit(128 + (signal === 'SIGINT' ? 2 : 15));
    }
  });
}

async function main() {
  const composeVersion = run('docker', ['compose', 'version', '--short'], { cwd: sourceRoot });
  assert(
    composeVersion.replace(/^v/, '') === '5.4.0',
    'Compose smoke requires Docker Compose 5.4.0',
  );
  run('docker', ['info', '--format', '{{.ServerVersion}}'], { cwd: sourceRoot, timeout: 30_000 });
  const selectedEdge = selectSmokeEdgeNetwork();
  edgeSubnet = selectedEdge.subnet;
  edgeProxyIpv4 = selectedEdge.proxyIpv4;
  edgeProxyCidr = selectedEdge.proxyCidr;
  Object.assign(smokeEnvironment, {
    LINEX_COMPOSE_EDGE_SUBNET: edgeSubnet,
    LINEX_COMPOSE_EDGE_PROXY_IPV4: edgeProxyIpv4,
    LINEX_COMPOSE_EDGE_PROXY_CIDR: edgeProxyCidr,
  });

  cpSync(sourceRoot, workspace, { recursive: true, filter: includeInCopy });
  workspaceCopied = true;

  // Rendering is deliberately proven before ignored local credential files exist.
  compose(['config', '--quiet']);
  run('node', ['tooling/local-stack.mjs', 'prepare']);
  loadCanaries();

  compose(['up', '--detach', '--build'], {
    timeout: 1_500_000,
  });
  await waitForStack();

  const edgeNetwork = inspectProjectNetwork('edge');
  assert(
    edgeNetwork.IPAM.Config.some((config) => config.Subnet === edgeSubnet),
    `smoke edge network did not use selected collision-free subnet ${edgeSubnet}`,
  );

  for (const service of [
    'postgres-bootstrap',
    'manager-migrate',
    'object-store-init',
    'postgres-contract',
    'object-roundtrip',
    'stack-probe',
  ]) {
    assertOneShot(service);
  }
  for (const service of [
    'postgres',
    'manager',
    'manager-ui',
    'object-store',
    'fake-plane',
    'fake-github',
    'fake-hetzner',
    'fake-codex',
    'github-oauth-fake',
  ]) {
    assertRunningHealthy(service);
  }

  await waitFor(`http://127.0.0.1:${managerPort}/health/live`);
  await waitFor(`http://127.0.0.1:${managerPort}/health/ready`);
  const migrationState = postgres(
    "SELECT count(*)::text||':'||max(version)::text||':'||bool_and(success)::text FROM linex._sqlx_migrations;",
  );
  assert(
    migrationState.trim() === '28:28:true',
    'Compose did not apply the complete schema-28 history',
  );
  await waitFor(`http://127.0.0.1:${uiPort}/@vite/client`);
  await waitFor(`http://127.0.0.1:${githubOAuthPort}/health`);
  for (const path of ['/login', '/not-found']) {
    const response = await fetch(`http://127.0.0.1:${uiPort}${path}`);
    const csp = response.headers.get('content-security-policy') ?? '';
    assert(csp.includes("frame-ancestors 'none'"), `${path} lacks frame denial in CSP`);
    assert(csp.includes("script-src 'self' 'unsafe-eval'"), `${path} lacks development script CSP`);
    assert(csp.includes("style-src 'self' 'unsafe-inline'"), `${path} lacks development style CSP`);
    assert(csp.includes('ws://127.0.0.1:*'), `${path} lacks scoped HMR WebSocket allowance`);
    assert(response.headers.get('x-frame-options') === 'DENY', `${path} lacks X-Frame-Options`);
    assert(response.headers.get('x-content-type-options') === 'nosniff', `${path} lacks nosniff`);
    assert(response.headers.get('referrer-policy') === 'no-referrer', `${path} leaks referrers`);
    assert(response.headers.get('permissions-policy'), `${path} lacks Permissions-Policy`);
    assert(
      response.headers.get('cross-origin-opener-policy') === 'same-origin',
      `${path} lacks COOP`,
    );
    assert(
      response.headers.get('cross-origin-resource-policy') === 'same-site',
      `${path} lacks CORP`,
    );
    assert(response.headers.get('cache-control') === 'no-store', `${path} is cacheable`);
    assert(
      !response.headers.has('strict-transport-security'),
      `${path} enables HSTS in development`,
    );
  }
  await assertHmrUpdate();

  const manager = inspectService('manager');
  const managerEnvironment = manager.Config.Env.join('\n');
  assert(
    !managerEnvironment.includes('LINEX_DATABASE_MIGRATION'),
    'Manager received migration configuration',
  );
  assert(
    managerEnvironment.includes(`LINEX_TRUSTED_PROXY_CIDRS=${edgeProxyCidr}`),
    'Manager trusted-proxy CIDR does not match the isolated smoke proxy',
  );
  assert(
    managerEnvironment.includes('LINEX_GITHUB_OAUTH_MODE=fake'),
    'Manager does not use the explicit local OAuth fake mode',
  );
  assert(
    managerEnvironment.includes('LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE=') &&
      !managerEnvironment.includes('LINEX_GITHUB_OAUTH_CLIENT_SECRET='),
    'Manager OAuth credential is not file-backed',
  );
  assert(
    manager.Config.Entrypoint.includes('/usr/local/bin/linex-manager-watch'),
    'Manager does not use the reviewed hot-reload entrypoint',
  );
  const managerEntrypoint = readFileSync(
    join(workspace, 'deploy/compose/images/manager-dev/entrypoint.sh'),
    'utf8',
  );
  assert(/--\s+serve\s*$/.test(managerEntrypoint.trim()), 'Manager entrypoint does not run serve');
  assert(!/\bmigrate\b/.test(managerEntrypoint), 'normal Manager entrypoint runs migrations');
  const migratorEnvironment = inspectService('manager-migrate').Config.Env.join('\n');
  assert(
    migratorEnvironment.includes('LINEX_DATABASE_URL_FILE'),
    'migrator lacks runtime verification URL',
  );
  assert(
    migratorEnvironment.includes('LINEX_DATABASE_MIGRATION_URL_FILE'),
    'migrator lacks migration URL',
  );
  assertLoopbackPort('manager', '8080');
  assertLoopbackPort('manager-ui', '5173');
  assertLoopbackPort('github-oauth-fake', '8080');
  for (const service of [
    'postgres',
    'object-store',
    'fake-plane',
    'fake-github',
    'fake-hetzner',
    'fake-codex',
  ]) {
    assertNoPublishedPorts(service);
  }
  const managerNetworks = Object.keys(manager.NetworkSettings.Networks);
  assert(
    !managerNetworks.some((name) => name.endsWith('_providers')),
    'Manager joined unrelated availability-only fake network',
  );
  assert(
    managerNetworks.some((name) => name.endsWith('_github-oauth')),
    'Manager lacks the narrowly scoped OAuth fake network',
  );
  assert(
    !managerNetworks.some((name) => name.endsWith('_github-oauth-browser')),
    'Manager joined the OAuth fake browser-ingress network',
  );
  assert(
    !managerNetworks.some((name) => name.endsWith('_storage')),
    'Manager joined storage network',
  );

  compose(['run', '--rm', '--no-deps', 'object-store-init']);

  const starts = managerStartCount();
  appendFileSync(join(workspace, 'crates/manager/src/lib.rs'), '\n');
  await waitForManagerRestart(starts);

  compose(['--profile', 'proxy', 'up', '--detach', 'traefik']);
  await waitFor(`http://127.0.0.1:${proxyPort}/health/live`);
  await waitFor(`http://127.0.0.1:${proxyPort}/api/v1/not-implemented`, 404);
  const callbackLocator = randomBytes(32).toString('base64url');
  canaries.push(callbackLocator);
  const callback = await fetch(`http://127.0.0.1:${proxyPort}/webhooks/plane/${callbackLocator}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
    signal: AbortSignal.timeout(3_000),
  });
  const callbackBody = await callback.text();
  assertNoCanary(callbackBody, 'Plane callback response');
  assert(
    callback.status === 400 && JSON.parse(callbackBody).error?.code === 'invalid_request',
    'Traefik did not route Plane callback to Manager admission',
  );
  await waitFor(`http://127.0.0.1:${proxyPort}/webhooks/not-implemented`, 404);
  await waitFor(`http://127.0.0.1:${proxyPort}/worker/not-implemented`, 404);
  await waitFor(`http://127.0.0.1:${proxyPort}/@vite/client`);
  await waitFor(`http://127.0.0.1:${proxyPort}/health/live`, 200, 30_000, {
    Forwarded: 'for=not-an-ip;proto=file',
    'X-Forwarded-For': 'also-not-an-ip',
    'X-Forwarded-Proto': 'javascript',
  });
  assertLoopbackPort('traefik', '8080');
  const traefik = inspectService('traefik');
  assert(
    Object.values(traefik.NetworkSettings.Networks).some(
      (network) => network.IPAddress === edgeProxyIpv4,
    ),
    'Traefik did not receive the isolated smoke proxy address',
  );
  assert(
    !traefik.Mounts.some((mount) => mount.Source?.includes('docker.sock')),
    'Traefik mounts the Docker socket',
  );
  await waitFor(`http://127.0.0.1:${proxyPort}/api/rawdata`, 404);
  const proxyLogs = compose(['--profile', 'proxy', 'logs', '--no-color', 'traefik', 'manager']);
  assert(proxyLogs.includes('/webhooks/not-implemented'), 'Traefik access-log control was absent');

  const marker = '01991e31-6b31-7000-8000-000000000161';
  const markerUser = '01991e31-6b31-7000-8000-000000000162';
  postgres(
    `INSERT INTO linex.users(id, created_at, lifecycle_state, revision, updated_at) VALUES ('${markerUser}', now(), 'active', 1, now());\n` +
      `INSERT INTO linex.organizations(id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation) VALUES ('${marker}', now(), 'Persistence marker', 'active', 1, now(), '${markerUser}', 1);\n`,
  );
  compose(['--profile', 'proxy', 'stop', '--timeout', '15']);
  const stoppedPostgres = inspectService('postgres');
  assert(stoppedPostgres.State.ExitCode === 0, 'PostgreSQL did not stop cleanly');
  const stoppedPostgresLogs = compose(['logs', '--no-color', 'postgres']);
  assert(
    !/unexpected error when forwarding signal/i.test(stoppedPostgresLogs),
    'PostgreSQL shutdown failed through the container init process',
  );
  compose(['--profile', 'proxy', 'start']);
  await waitFor(`http://127.0.0.1:${managerPort}/health/ready`);
  await waitFor(`http://127.0.0.1:${uiPort}/@vite/client`);
  assert(
    postgres(`SELECT count(*) FROM linex.organizations WHERE id = '${marker}';\n`) === '1',
    'stop/start did not preserve PostgreSQL data',
  );
  const restartedPostgresLogs = compose(['logs', '--no-color', 'postgres']);
  assert(
    !/database system was interrupted/i.test(restartedPostgresLogs),
    'PostgreSQL restart required crash recovery after normal stop',
  );
  postgres(`DELETE FROM linex.organizations WHERE id = '${marker}';\n`);
  postgres(`DELETE FROM linex.users WHERE id = '${markerUser}';\n`);
  compose(['run', '--rm', '--no-deps', 'object-store-init']);

  if (process.env.LINEX_SMOKE_INJECT_FAILURE === 'canary-file') {
    writeFileSync(join(workspace, 'synthetic-canary-leak.txt'), `${canaries[0]}\n`, {
      encoding: 'utf8',
      mode: 0o600,
    });
    fail('bounded injected smoke failure after persistence verification');
  }
  if (process.env.LINEX_SMOKE_INJECT_FAILURE === '1') {
    fail('bounded injected smoke failure after persistence verification');
  }

  const logs = composeLogs();
  assertNoCanary(logs, 'Compose logs');
  assertNoCanariesOutsideSecrets(workspace);
  console.log(
    `Compose smoke passed for ${project}: migration v28, readiness, hot reload, HMR, private S3, fakes, proxy, and persistence`,
  );
}

let error;
try {
  await main();
} catch (caught) {
  let diagnostics = '';
  let postgresDiagnostics = '';
  let fileScanFailure = '';
  if (workspaceCopied) {
    try {
      diagnostics = composeLogs();
    } catch (diagnosticError) {
      diagnostics = `unable to collect bounded Compose logs: ${diagnosticError.message}`;
    }
    try {
      postgresDiagnostics = compose([
        'logs',
        '--no-color',
        '--tail',
        '100',
        'postgres',
        'postgres-bootstrap',
      ]);
    } catch (diagnosticError) {
      postgresDiagnostics = `unable to collect PostgreSQL startup logs: ${diagnosticError.message}`;
    }
    try {
      assertNoCanariesOutsideSecrets(workspace);
    } catch (scanError) {
      fileScanFailure = `\nFailure-path generated-file scan: ${scanError.message}`;
    }
  }
  error = new Error(
    `${caught.message}${fileScanFailure}\nBounded Compose diagnostics:\n${redact(diagnostics).slice(-12000)}\nTargeted PostgreSQL startup diagnostics:\n${redact(postgresDiagnostics).slice(-6000)}`,
    {
      cause: caught,
    },
  );
}
try {
  cleanup();
} catch (cleanupError) {
  error = error
    ? new AggregateError([error, cleanupError], 'smoke and cleanup both failed')
    : cleanupError;
}
if (error) throw error;
