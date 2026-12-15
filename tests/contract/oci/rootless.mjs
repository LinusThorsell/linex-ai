import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { setTimeout as delay } from 'node:timers/promises';

const suffix = randomBytes(5).toString('hex');
const name = `linex-oci-${suffix}`;
const tmp = mkdtempSync(join(tmpdir(), 'linex-oci-'));
const image =
  'docker:29.6.2-dind-rootless@sha256:212a9e782c7119fd6a212beaab6b7665a29b663d894d0f6201710c89575ad0ae';
const address = '11.89.0.10';
const socket = 'unix:///run/user/1000/docker.sock';
const ref = 'registry.oci-broker.dev/team/private:fixture';
const password = randomBytes(24).toString('hex');
const bearer = randomBytes(24).toString('hex');
const canaries = [password, bearer, Buffer.from(`fixture:${password}`).toString('base64')];
let network = false;
let registry;
let broker;

function safeReport(value) {
  for (const canary of canaries) {
    if (value.includes(canary)) throw new Error('Credential canary leaked from the fixture');
  }
  return value;
}

function run(cmd, args, allowFailure = false) {
  const result = spawnSync(cmd, args, {
    encoding: 'utf8',
    timeout: 180_000,
    maxBuffer: 8 * 1024 * 1024,
  });
  const output = safeReport(result.stdout ?? '') + safeReport(result.stderr ?? '');
  if (!allowFailure && result.status !== 0)
    throw new Error(`${cmd} ${args[0]} failed with status ${result.status}\n${output}`);
  return result;
}

const docker = (...args) => run('docker', args);
const exec = (...args) => docker('exec', '--user', '0', name, ...args);
const rootless = (...args) =>
  docker('exec', '--user', '1000:1000', name, 'docker', '--host', socket, ...args);

async function waitFor(args) {
  for (let attempt = 0; attempt < 250; attempt += 1) {
    const probe = run('docker', ['exec', '--user', '0', name, ...args], true);
    if (probe.status === 0) return;
    await delay(100);
  }
  throw new Error(`Fixture did not become ready for ${args[0]}`);
}

function start(args) {
  const child = spawn('docker', ['exec', '--user', '0', name, ...args], {
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const output = [];
  child.stdout.on('data', (data) => output.push(data));
  child.stderr.on('data', (data) => output.push(data));
  const result = new Promise((resolve) =>
    child.once('close', (status) =>
      resolve({
        status,
        output: Buffer.concat(output).toString(),
      }),
    ),
  );
  return { child, result };
}

try {
  const build = run('cargo', [
    'test',
    '--locked',
    '-p',
    'linex-manager',
    '--test',
    'oci_runtime',
    '--no-run',
    '--message-format=json',
  ]);
  const executable = build.stdout
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
    .find((message) => message.target?.name === 'oci_runtime' && message.executable)?.executable;
  if (!executable) throw new Error('Broker contract test executable was not built');

  // A private bridge gives the fixture a public-class address with no route
  // outside the test stack. No ports, host config, or host Docker socket mount.
  docker('pull', image);
  docker('network', 'create', '--internal', '--subnet', '11.89.0.0/24', name);
  network = true;
  docker(
    'run',
    '--detach',
    '--name',
    name,
    '--privileged',
    '--network',
    name,
    '--ip',
    address,
    '--add-host',
    `registry.oci-broker.dev:${address}`,
    '--add-host',
    `wrongcert.oci-broker.dev:${address}`,
    '--mount',
    'type=bind,src=/nix/store,dst=/nix/store,readonly',
    image,
    'dockerd',
    `--host=${socket}`,
    '--storage-driver=vfs',
  );
  await waitFor(['docker', '--host', socket, 'info']);
  if (!rootless('info', '--format', '{{json .SecurityOptions}}').stdout.includes('name=rootless'))
    throw new Error('Disposable daemon must attest rootless mode');

  run('openssl', [
    'req',
    '-new',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-days',
    '1',
    '-subj',
    '/CN=Linex OCI fixture CA',
    '-keyout',
    join(tmp, 'ca.key'),
    '-out',
    join(tmp, 'ca.crt'),
  ]);
  run('openssl', [
    'req',
    '-new',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-subj',
    '/CN=registry.oci-broker.dev',
    '-keyout',
    join(tmp, 'fixture.key'),
    '-out',
    join(tmp, 'fixture.csr'),
  ]);
  writeFileSync(
    join(tmp, 'fixture.ext'),
    'basicConstraints=CA:FALSE\nsubjectAltName=DNS:registry.oci-broker.dev\n',
  );
  run('openssl', [
    'x509',
    '-req',
    '-in',
    join(tmp, 'fixture.csr'),
    '-days',
    '1',
    '-CA',
    join(tmp, 'ca.crt'),
    '-CAkey',
    join(tmp, 'ca.key'),
    '-CAcreateserial',
    '-extfile',
    join(tmp, 'fixture.ext'),
    '-out',
    join(tmp, 'fixture.crt'),
  ]);
  docker('cp', join(tmp, 'fixture.key'), `${name}:/root/fixture.key`);
  docker('cp', join(tmp, 'fixture.crt'), `${name}:/root/fixture.crt`);
  docker('cp', join(tmp, 'ca.crt'), `${name}:/root/ca.crt`);
  writeFileSync(join(tmp, 'password'), password, { mode: 0o600 });
  writeFileSync(join(tmp, 'bearer'), bearer, { mode: 0o600 });
  docker('cp', join(tmp, 'password'), `${name}:/root/fixture-password`);
  docker('cp', join(tmp, 'bearer'), `${name}:/root/fixture-bearer`);
  docker('cp', 'tests/contract/oci/registry-fixture.mjs', `${name}:/root/fixture.mjs`);
  docker('cp', executable, `${name}:/root/oci-runtime`);
  exec('chmod', '0700', '/root');
  exec(
    'sh',
    '-ec',
    'tar -C / -cf /root/fixture-layer.tar bin/busybox lib/ld-musl-* lib/libc.musl-*',
  );
  registry = start(['env', `OCI_FIXTURE_BIND=${address}`, process.execPath, '/root/fixture.mjs']);
  await waitFor(['test', '-f', '/root/fixture-ready']);

  broker = start([
    'env',
    'SSL_CERT_FILE=/root/ca.crt',
    '/root/oci-runtime',
    '--ignored',
    'production_adapter_loads_registered_image_into_rootless_docker',
  ]);
  await Promise.race([
    waitFor(['test', '-f', '/root/fixture-pull-active']),
    broker.result.then(({ output }) => {
      throw new Error(safeReport(output));
    }),
  ]);
  const pid = exec('pidof', 'oci-runtime').stdout.trim();
  if (!/^\d+$/.test(pid)) throw new Error('Expected one active trusted broker');
  const descriptors = exec('ls', '-l', `/proc/${pid}/fd`).stdout;
  if (!descriptors.includes('/dev/shm/.linex-oci-') || !descriptors.includes('(deleted)'))
    throw new Error('Expected unlinked authorization during authenticated I/O');
  const privateFd = descriptors.match(/\s(\d+) -> \/dev\/shm\/\.linex-oci-[^ ]+ \(deleted\)/)?.[1];
  if (!privateFd) throw new Error('Expected a live authorization descriptor');
  docker(
    'exec',
    '--user',
    '1000:1000',
    name,
    'sh',
    '-ec',
    'test ! -r "$1" && test ! -r "$2" && test ! -r "$3"',
    'agent',
    `/proc/${pid}/fd/${privateFd}`,
    `/proc/${pid}/environ`,
    '/root/fixture.key',
  );

  const result = await broker.result;
  const output = safeReport(result.output);
  if (result.status !== 0 || !output.includes('1 passed'))
    throw new Error(`OCI adapter contract failed\n${output}`);
  const answer = rootless('run', '--rm', '--pull=never', '--network=none', ref).stdout.trim();
  if (answer !== 'rootless-oci-image-ok') throw new Error('Verified image could not run');
  const compose = '/tmp/oci-fixture-compose.yml';
  const service = `services:\n  fixture:\n    image: ${ref}\n    pull_policy: never\n    network_mode: none\n`;
  docker(
    'exec',
    '--user',
    '1000:1000',
    name,
    'sh',
    '-ec',
    'printf "%s" "$1" > "$2"',
    'agent',
    service,
    compose,
  );
  const composeResult = rootless('compose', '-f', compose, 'run', '--rm', '--no-deps', 'fixture');
  if (composeResult.stdout.trim() !== 'rootless-oci-image-ok')
    throw new Error('Compose could not use the pre-pulled image');
  rootless('image', 'inspect', ref);
  safeReport(docker('logs', name).stderr);
  if (exec('find', '/dev/shm', '-name', '.linex-oci-*').stdout.trim())
    throw new Error('Unexpected recoverable authorization file');
  console.log(
    'The authorized image ran in rootless Docker. The agent could not read live authorization.',
  );
} finally {
  registry?.child.kill();
  broker?.child.kill();
  run('docker', ['rm', '-f', '-v', name], true);
  if (network) run('docker', ['network', 'rm', name], true);
  rmSync(tmp, { recursive: true, force: true });
}
