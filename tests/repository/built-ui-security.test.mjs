import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { createServer } from 'node:net';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

const root = fileURLToPath(new URL('../../', import.meta.url));
const uiRoot = join(root, 'manager-ui');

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

function files(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    return entry.isDirectory() ? files(path) : [path];
  });
}

async function waitForResponse(url, process) {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    if (process.exitCode !== null) throw new Error('built UI server exited before becoming ready');
    try {
      const response = await fetch(url);
      if (response.status < 500) return response;
    } catch {
      // The adapter-node listener may still be starting.
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error('built UI server did not become ready');
}

async function stop(process) {
  if (process.exitCode !== null) return;
  process.kill('SIGTERM');
  await Promise.race([
    new Promise((resolve) => process.once('exit', resolve)),
    new Promise((resolve) => setTimeout(resolve, 5_000)),
  ]);
  if (process.exitCode === null) process.kill('SIGKILL');
}

async function withBuiltServer({ managerUrl, origin, environment }, assertion) {
  const port = await freePort();
  const server = spawn('node', ['build'], {
    cwd: uiRoot,
    env: {
      ...process.env,
      HOST: '127.0.0.1',
      PORT: String(port),
      ORIGIN: origin,
      LINEX_ENVIRONMENT: environment,
      LINEX_PUBLIC_MANAGER_URL: managerUrl,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  const output = [];
  server.stdout.on('data', (chunk) => output.push(chunk.toString()));
  server.stderr.on('data', (chunk) => output.push(chunk.toString()));
  try {
    await waitForResponse(`http://127.0.0.1:${port}/login`, server);
    await assertion(`http://127.0.0.1:${port}`);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    throw new Error(`${message}\nbuilt UI output:\n${output.join('').slice(-4000)}`, {
      cause: error,
    });
  } finally {
    await stop(server);
  }
}

test('built UI responses allow exact Manager origins and never cache immutable-path errors', async () => {
  const build = spawnSync('corepack', ['pnpm', '--filter', '@linex/manager-ui', 'build'], {
    cwd: root,
    encoding: 'utf8',
    env: { ...process.env, NODE_ENV: 'production' },
    timeout: 120_000,
  });
  assert.equal(build.status, 0, `${build.stdout}${build.stderr}`);

  const immutableRoot = join(uiRoot, 'build/client/_app/immutable');
  const asset = files(immutableRoot).find((path) => path.endsWith('.js'));
  assert(asset, 'production build must contain a fingerprinted JavaScript asset');
  assert(
    files(immutableRoot).some((path) => path.endsWith('.woff2')),
    'production build must contain the locally bundled Manager UI font',
  );
  const assetPath = `/_app/immutable/${relative(immutableRoot, asset)}`;

  await withBuiltServer(
    {
      managerUrl: 'https://example.com:8443',
      origin: 'https://example.com',
      environment: 'production',
    },
    async (baseUrl) => {
      const document = await fetch(`${baseUrl}/login`);
      assert.equal(document.status, 200);
      assert.equal(document.headers.get('cache-control'), 'no-store');
      const policy = document.headers.get('content-security-policy');
      assert(policy);
      assert.match(policy, /connect-src[^;]*'self'/);
      assert.match(policy, /connect-src[^;]*https:\/\/example\.com:8443(?:;|$)/);
      assert(!policy.includes('unsafe-inline'));
      assert(!policy.includes('unsafe-eval'));

      const existing = await fetch(`${baseUrl}${assetPath}`);
      assert.equal(existing.status, 200);
      assert.match(existing.headers.get('cache-control') ?? '', /max-age=31536000/);
      assert.match(existing.headers.get('cache-control') ?? '', /immutable/);

      const missing = await fetch(`${baseUrl}/_app/immutable/chunks/missing-review-asset.js`);
      assert.equal(missing.status, 404);
      assert.equal(missing.headers.get('cache-control'), 'no-store');
    },
  );

  for (const managerUrl of ['http://localhost:8080', 'http://127.0.0.1:8080']) {
    await withBuiltServer(
      {
        managerUrl,
        origin: managerUrl.replace(':8080', ':5173'),
        environment: 'development',
      },
      async (baseUrl) => {
        const response = await fetch(`${baseUrl}/login`);
        assert.equal(response.status, 200);
        assert.match(
          response.headers.get('content-security-policy') ?? '',
          new RegExp(`connect-src[^;]*${managerUrl.replaceAll('.', '\\.')}(?:;|$)`),
        );
      },
    );
  }
});
