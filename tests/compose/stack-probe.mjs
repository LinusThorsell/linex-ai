import net from 'node:net';

const endpoints = [
  ['manager liveness', 'http://manager:8080/health/live', (body) => body.status === 'alive'],
  ['manager readiness', 'http://manager:8080/health/ready', (body) => body.status === 'ready'],
  ['fake Plane', 'http://fake-plane:8080/health', fake('plane')],
  ['fake GitHub', 'http://fake-github:8080/health', fake('github')],
  ['fake Hetzner', 'http://fake-hetzner:8080/health', fake('hetzner')],
  ['fake Codex', 'http://fake-codex:8080/health', fake('codex')],
  [
    'GitHub OAuth behavioral fake',
    'http://github-oauth-fake:8080/health',
    (body) =>
      body.service === 'github-oauth' &&
      body.scope === 'behavioral-test-only' &&
      body.providerContractConformance === false &&
      body.implementationComplete === false,
  ],
];

function fake(service) {
  return (body) =>
    body.service === service &&
    body.scope === 'availability-only' &&
    body.providerContractConformance === false &&
    body.implementationComplete === false;
}

for (const [name, url, valid] of endpoints) {
  const response = await fetch(url, { signal: AbortSignal.timeout(5_000) });
  const body = await response.json();
  if (!response.ok || !valid(body)) {
    throw new Error(`${name} did not satisfy its bounded availability contract`);
  }
}

await new Promise((resolve, reject) => {
  const socket = net.createConnection({ host: 'manager-ui', port: 5173 });
  socket.setTimeout(5_000);
  socket.once('connect', () => {
    socket.destroy();
    resolve();
  });
  socket.once('timeout', () => socket.destroy(new Error('UI TCP probe timed out')));
  socket.once('error', reject);
});

console.log('Manager, UI, and availability-only fake services are reachable');
