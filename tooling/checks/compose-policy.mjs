import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const composePath = join(root, 'deploy/compose/compose.yaml');
const smokePath = join(root, 'deploy/compose/compose.smoke.yaml');

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

export function validateComposeSource(source, label = 'Compose source') {
  const rejected = [
    [/\bprivileged\s*:\s*true\b/i, 'privileged containers'],
    [/\bnetwork_mode\s*:\s*["']?host\b/i, 'host networking'],
    [/(?:^|\/)docker\.sock\b/i, 'Docker socket mounts'],
    [
      /\b(?:public-read|public-read-write|anonymous\s+(?:set|enable)|mc\s+anonymous)\b/i,
      'public object policies',
    ],
    [/\b(?:latest|main|master)@sha256:/i, 'floating semantic image tags'],
    [/\bLINEX_ENVIRONMENT\s*:\s*production[\s\S]{0,800}\bfake-/i, 'production fake selection'],
    [/\bfake-[\s\S]{0,800}\bLINEX_ENVIRONMENT\s*:\s*production/i, 'production fake selection'],
  ];
  for (const [pattern, policy] of rejected) {
    assert(!pattern.test(source), `${label} violates policy: ${policy}`);
  }

  for (const match of source.matchAll(
    /^\s*-\s*["']?((?:0\.0\.0\.0:|\[::\]:)?(?:\$\{[^}]+\}|\d+):(?:\$\{[^}]+\}|\d+)(?:\/tcp)?)["']?\s*$/gm,
  )) {
    assert(false, `${label} violates policy: wildcard published port ${match[1]}`);
  }

  for (const match of source.matchAll(
    /^ {2}manager:\s*\n([\s\S]*?)(?=^ {2}[a-zA-Z0-9_-]+:\s*$|^(?:networks|volumes|secrets|configs):|(?![\s\S]))/gm,
  )) {
    assert(
      !/LINEX_DATABASE_MIGRATION_(?:URL|URL_FILE)/.test(match[1]),
      `${label} violates policy: migration credentials in Manager service`,
    );
  }

  for (const match of source.matchAll(/^\s*image:\s*([^\s#]+)\s*$/gm)) {
    const image = match[1];
    assert(
      image.startsWith('linex/') || /:[^@\s]+@sha256:[0-9a-f]{64}$/.test(image),
      `${label} contains an unpinned external image: ${image}`,
    );
  }
}

export function validateWorkflowSource(source, label = 'workflow source') {
  assert(!/^\s*pull_request_target\s*:/m.test(source), `${label} uses pull_request_target`);
  assert(!/\$\{\{[^}]*\bsecrets\b[^}]*\}\}/.test(source), `${label} consumes repository secrets`);
  assert(
    !/^\s*(?:-\s*)?["'](?:uses|permissions)["']\s*:/m.test(source),
    `${label} quotes a security-sensitive workflow key`,
  );
  for (const match of source.matchAll(/^\s*-?\s*uses:\s*([^\s#]+)(?:\s+#.*)?$/gm)) {
    assert(/@[0-9a-f]{40}$/.test(match[1]), `${label} has an unpinned action: ${match[1]}`);
  }
}

function renderCompose(extraEnvironment = {}) {
  const result = spawnSync(
    'docker',
    [
      'compose',
      '--project-directory',
      join(root, 'deploy/compose'),
      '--file',
      composePath,
      '--file',
      smokePath,
      '--profile',
      'proxy',
      'config',
      '--format',
      'json',
    ],
    {
      cwd: root,
      encoding: 'utf8',
      env: {
        ...process.env,
        LINEX_HOST_UID: '1000',
        LINEX_HOST_GID: '1000',
        LINEX_MANAGER_PORT: '18080',
        LINEX_UI_PORT: '15173',
        LINEX_PROXY_PORT: '18088',
        ...extraEnvironment,
      },
    },
  );
  if (result.status !== 0) {
    throw new Error(
      `Compose policy could not render the canonical files: ${result.error?.message ?? result.stderr}`,
    );
  }
  return JSON.parse(result.stdout);
}

function validateRendered(config, expectedEdge) {
  assert(config.name === 'linex-dev', 'canonical Compose project name changed');
  const services = config.services;
  const rootException = new Set(['postgres']);
  for (const [name, service] of Object.entries(services)) {
    assert(service.privileged !== true, `${name} is privileged`);
    assert(service.network_mode !== 'host', `${name} uses host networking`);
    assert(service.read_only === true, `${name} lacks a read-only root filesystem`);
    assert(service.cap_drop?.includes('ALL'), `${name} does not drop all capabilities`);
    assert(
      service.security_opt?.includes('no-new-privileges:true'),
      `${name} lacks no-new-privileges`,
    );
    if (!rootException.has(name)) {
      assert(service.user && !/^0(?::0)?$/.test(service.user), `${name} does not declare non-root`);
    }
    if (!service.build) {
      assert(/@sha256:[0-9a-f]{64}$/.test(service.image), `${name} external image lacks digest`);
    }
    for (const volume of service.volumes ?? []) {
      assert(!String(volume.source).includes('docker.sock'), `${name} mounts Docker socket`);
    }
    for (const port of service.ports ?? []) {
      assert(port.host_ip === '127.0.0.1', `${name} has a wildcard/non-loopback port`);
    }
  }

  for (const name of [
    'postgres',
    'object-store',
    'fake-plane',
    'fake-github',
    'fake-hetzner',
    'fake-codex',
  ]) {
    assert((services[name].ports ?? []).length === 0, `${name} publishes an internal port`);
  }
  for (const name of ['manager', 'manager-ui', 'github-oauth-fake', 'traefik']) {
    assert(
      (services[name].ports ?? []).length === 1,
      `${name} lacks its one reviewed loopback port`,
    );
  }

  assert(services.postgres.init === false, 'PostgreSQL must receive shutdown directly as PID 1');
  assert(
    !(services.postgres.cap_add ?? []).includes('KILL'),
    'PostgreSQL must not regain CAP_KILL for init forwarding',
  );
  assert(
    (services.postgres.healthcheck?.test ?? []).some((command) =>
      String(command).includes('pg_isready -q -h 127.0.0.1'),
    ),
    'PostgreSQL health must prove final TCP readiness, not temporary init-socket readiness',
  );

  const managerEnvironment = services.manager.environment ?? {};
  assert(
    !Object.keys(managerEnvironment).some((name) => name.includes('MIGRATION')),
    'Manager service receives migration configuration',
  );
  assert(
    managerEnvironment.LINEX_GITHUB_API_VERSION === '2026-03-10',
    'GitHub REST API version was not preserved as an exact string',
  );
  assert(
    Object.hasOwn(services.manager.networks, 'database') &&
      Object.hasOwn(services.manager.networks, 'edge') &&
      Object.hasOwn(services.manager.networks, 'github-oauth'),
    'Manager lacks its database, edge, or narrowly scoped OAuth network',
  );
  assert(
    !Object.hasOwn(services.manager.networks, 'providers'),
    'Manager can reach availability-only provider fakes',
  );
  assert(
    !Object.hasOwn(services.manager.networks, 'storage'),
    'Manager can reach local object storage before its adapter exists',
  );
  assert(
    Object.hasOwn(services['github-oauth-fake'].networks, 'github-oauth') &&
      Object.hasOwn(services['github-oauth-fake'].networks, 'github-oauth-browser'),
    'OAuth fake lacks its internal Manager path or isolated browser ingress',
  );
  for (const [name, service] of Object.entries(services)) {
    if (name !== 'github-oauth-fake') {
      assert(
        !Object.hasOwn(service.networks ?? {}, 'github-oauth-browser'),
        `${name} joined the OAuth browser-ingress network`,
      );
    }
  }
  const migratorEnvironment = services['manager-migrate'].environment ?? {};
  assert(migratorEnvironment.LINEX_DATABASE_URL_FILE, 'migrator lacks runtime verification URL');
  assert(migratorEnvironment.LINEX_DATABASE_MIGRATION_URL_FILE, 'migrator lacks migration URL');

  for (const name of ['database', 'storage', 'providers', 'github-oauth']) {
    assert(config.networks[name].internal === true, `${name} network must be internal`);
  }
  assert(
    config.networks.edge.internal !== true,
    'edge network cannot reach published development clients',
  );
  assert(
    config.networks['github-oauth-browser'].internal !== true,
    'OAuth browser-ingress network must support its reviewed loopback port',
  );
  assert(
    config.networks.edge.ipam.config.some((entry) => entry.subnet === expectedEdge.subnet),
    'edge network did not render its reviewed subnet',
  );
  assert(
    services.traefik.networks.edge.ipv4_address === expectedEdge.proxyIpv4,
    'Traefik address does not match the reviewed edge allocation',
  );
  assert(
    managerEnvironment.LINEX_TRUSTED_PROXY_CIDRS === expectedEdge.proxyCidr,
    'Manager trusted-proxy CIDR does not match the reviewed edge allocation',
  );
  assert(services.traefik.profiles?.includes('proxy'), 'Traefik is not optional');
}

const source = `${readFileSync(composePath, 'utf8')}\n${readFileSync(smokePath, 'utf8')}`;
validateComposeSource(source, 'canonical Compose source');
validateRendered(renderCompose(), {
  subnet: '172.30.0.0/24',
  proxyIpv4: '172.30.0.10',
  proxyCidr: '172.30.0.10/32',
});
validateRendered(
  renderCompose({
    LINEX_COMPOSE_EDGE_SUBNET: '10.250.42.0/24',
    LINEX_COMPOSE_EDGE_PROXY_IPV4: '10.250.42.10',
    LINEX_COMPOSE_EDGE_PROXY_CIDR: '10.250.42.10/32',
  }),
  {
    subnet: '10.250.42.0/24',
    proxyIpv4: '10.250.42.10',
    proxyCidr: '10.250.42.10/32',
  },
);

for (const directory of ['manager-dev', 'ui-dev', 's3-dev', 's3-client', 'github-oauth-fake']) {
  const dockerfile = readFileSync(
    join(root, 'deploy/compose/images', directory, 'Dockerfile'),
    'utf8',
  );
  for (const match of dockerfile.matchAll(/^FROM\s+([^\s]+)$/gm)) {
    assert(
      /:[^@]+@sha256:[0-9a-f]{64}$/.test(match[1]),
      `${directory} base image lacks tag+digest`,
    );
  }
  assert(
    !/\b(?:apt-get|apt|apk|dnf|yum)\s+(?:install|add)\b/.test(dockerfile),
    `${directory} installs unpinned OS packages`,
  );
  assert(!/curl[^\n]*\|\s*(?:sh|bash)/.test(dockerfile), `${directory} uses curl-pipe-shell`);
}

const managerEntrypoint = readFileSync(
  join(root, 'deploy/compose/images/manager-dev/entrypoint.sh'),
  'utf8',
);
assert(/--\s+serve\s*$/.test(managerEntrypoint.trim()), 'Manager entrypoint must run serve');
assert(!/\bmigrate\b/.test(managerEntrypoint), 'Manager entrypoint must never run migrations');
assert(!/\bminio(?:\/|:|\s)/i.test(source), 'archived MinIO image returned to Compose');

for (const provider of ['plane', 'github', 'hetzner', 'codex']) {
  const mapping = JSON.parse(
    readFileSync(join(root, 'deploy/compose/fake', provider, 'mappings/health.json'), 'utf8'),
  );
  const body = mapping.response.jsonBody;
  assert(
    body.scope === 'availability-only',
    `${provider} fake claims behavior beyond availability`,
  );
  assert(body.providerContractConformance === false, `${provider} fake claims conformance`);
  assert(body.implementationComplete === false, `${provider} fake claims completeness`);
}

const traefikSource = readdirSync(join(root, 'deploy/compose/traefik'))
  .map((name) => readFileSync(join(root, 'deploy/compose/traefik', name), 'utf8'))
  .join('\n');
assert(/dashboard:\s*false/.test(traefikSource), 'Traefik dashboard is not disabled');
assert(/insecure:\s*false/.test(traefikSource), 'Traefik insecure API is not disabled');
assert(!/providers:\s*\n\s*docker:/m.test(traefikSource), 'Traefik Docker provider is enabled');

console.log(
  'Compose images, privileges, ports, networks, credentials, storage, fakes, and proxy policy passed.',
);
