import { randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:net';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const composeDirectory = `${root}/deploy/compose`;
const composeFile = `${composeDirectory}/compose.yaml`;
const suffix = randomBytes(6).toString('hex');
const project = `linex-e2e-${suffix}`;

function run(program, args, options = {}) {
  const timeout = options.timeout ?? 1_200_000;
  const result = spawnSync(program, args, {
    cwd: options.cwd ?? root,
    env: options.env ?? process.env,
    encoding: 'utf8',
    timeout,
    maxBuffer: 32 * 1024 * 1024,
  });
  if (result.status !== 0) {
    const failure =
      result.error?.code === 'ETIMEDOUT' ? `timed out after ${timeout / 1000}s` : 'failed';
    throw new Error(
      `${program} ${args[0] ?? ''} ${failure}: ${`${result.stdout ?? ''}${result.stderr ?? ''}`.slice(-6000)}`,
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

function selectE2eEdgeNetwork() {
  const identifiers = run('docker', ['network', 'ls', '--quiet']).split(/\s+/).filter(Boolean);
  const networks = identifiers.length
    ? JSON.parse(run('docker', ['network', 'inspect', ...identifiers]))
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

    const probeNetwork = `${project}-edge-probe`;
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
        `linex.e2e.probe=${project}`,
        probeNetwork,
      ],
      { cwd: root, encoding: 'utf8', timeout: 30_000, maxBuffer: 1024 * 1024 },
    );
    const output = `${probe.stdout ?? ''}${probe.stderr ?? ''}`;
    if (probe.status === 0) {
      run('docker', ['network', 'rm', probeNetwork], { timeout: 30_000 });
      return { subnet, proxyIpv4: `${base}.10`, proxyCidr: `${base}.10/32` };
    }
    if (/overlap|address space|pool request/i.test(output)) continue;
    throw new Error(`edge-network allocation probe failed: ${output.trim().slice(-2000)}`);
  }
  throw new Error('no collision-free private /24 is available for the E2E edge network');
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
const edge = selectE2eEdgeNetwork();
const environment = {
  ...process.env,
  LINEX_HOST_UID: String(process.getuid?.() ?? 1000),
  LINEX_HOST_GID: String(process.getgid?.() ?? 1000),
  LINEX_MANAGER_PORT: String(managerPort),
  LINEX_UI_PORT: String(uiPort),
  LINEX_GITHUB_OAUTH_PORT: String(providerPort),
  LINEX_COMPOSE_EDGE_SUBNET: edge.subnet,
  LINEX_COMPOSE_EDGE_PROXY_IPV4: edge.proxyIpv4,
  LINEX_COMPOSE_EDGE_PROXY_CIDR: edge.proxyCidr,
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
  try {
    const shard = process.env.PLAYWRIGHT_TEST_SHARD;
    const args = ['pnpm', '--filter', '@linex/manager-ui', 'test:e2e'];
    if (shard) args.push(`--shard=${shard}`);
    process.stdout.write('Running the Playwright browser suite against the isolated stack.\n');
    run('corepack', args, {
      env: browserEnvironment,
      timeout: 600_000,
    });
  } catch (error) {
    // Keep bounded server-side evidence before isolated cleanup removes the
    // container. A browser's generic SSR 500 cannot identify its cause.
    const diagnostics = spawnSync(
      'docker',
      [...compose, 'logs', '--no-color', '--tail', '120', 'manager-ui'],
      {
        cwd: root,
        env: environment,
        encoding: 'utf8',
        timeout: 10_000,
        maxBuffer: 2 * 1024 * 1024,
      },
    );
    const detail = `${diagnostics.stdout ?? ''}${diagnostics.stderr ?? ''}`.slice(-8000);
    const message = error instanceof Error ? error.message : String(error);
    throw new Error(`${message}\nUI server diagnostics:\n${detail}`, { cause: error });
  }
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
