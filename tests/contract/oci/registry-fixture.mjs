import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:https';
import { gzipSync } from 'node:zlib';

const hostname = 'registry.oci-broker.dev';
const password = readFileSync('/root/fixture-password', 'utf8');
const credential = Buffer.from(`fixture:${password}`).toString('base64');
const token = readFileSync('/root/fixture-bearer', 'utf8');
const digest = (bytes) => 'sha256:' + createHash('sha256').update(bytes).digest('hex');
const layer = readFileSync('/root/fixture-layer.tar');
const compressed = gzipSync(layer);
const config = Buffer.from(
  JSON.stringify({
    architecture: process.arch === 'arm64' ? 'arm64' : 'amd64',
    os: 'linux',
    config: { Cmd: ['/bin/busybox', 'echo', 'rootless-oci-image-ok'] },
    rootfs: { type: 'layers', diff_ids: [digest(layer)] },
  }),
);
const manifestType = 'application/vnd.oci.image.manifest.v1+json';
const manifest = Buffer.from(
  JSON.stringify({
    schemaVersion: 2,
    mediaType: manifestType,
    config: {
      digest: digest(config),
      size: config.length,
      mediaType: 'application/vnd.oci.image.config.v1+json',
    },
    layers: [
      {
        digest: digest(compressed),
        size: compressed.length,
        mediaType: 'application/vnd.oci.image.layer.v1.tar+gzip',
      },
    ],
  }),
);
writeFileSync('/root/fixture-image-id', digest(config));

function reply(response, code, body, headers = {}) {
  response.writeHead(code, { ...headers, Connection: 'close' });
  response.end(body);
}

const server = createServer(
  { key: readFileSync('/root/fixture.key'), cert: readFileSync('/root/fixture.crt') },
  (request, response) => {
    const url = new URL(request.url, `https://${hostname}`);
    const match = /^\/v2\/(team\/[a-z-]+)\/(.+)$/.exec(url.pathname);
    if (request.method !== 'GET') return reply(response, 405, '');
    const authorization = request.headers.authorization;
    if (url.pathname === '/token') {
      if (
        authorization !== `Basic ${credential}` ||
        url.searchParams.get('service') !== hostname ||
        !/^repository:team\/[a-z-]+:pull$/.test(url.searchParams.get('scope') ?? '') ||
        [...url.searchParams].length !== 2
      ) {
        return reply(response, 403, token);
      }
      return reply(response, 200, JSON.stringify({ token }));
    }
    if (!match) return reply(response, 404, '');
    const [, repository, resource] = match;
    if (resource === 'tags/list') {
      if (authorization === `Basic ${credential}` && url.search === '?n=1')
        return reply(response, 200, JSON.stringify({ name: repository, tags: ['fixture'] }));
      return reply(response, 401, '', { 'WWW-Authenticate': 'Basic realm="fixture"' });
    }
    if (resource === 'manifests/fixture' && authorization !== `Bearer ${token}`) {
      const bad = repository === 'team/wrong-challenge';
      const realm = bad ? 'https://other.oci-broker.dev/token' : `https://${hostname}/token`;
      return reply(response, 401, '', {
        'WWW-Authenticate': `Bearer realm="${realm}",service="${hostname}",scope="repository:${repository}:pull"`,
      });
    }
    if (authorization !== `Bearer ${token}`) return reply(response, 403, token);
    if (resource === 'manifests/fixture') {
      if (repository === 'team/private') {
        const hosts = readFileSync('/etc/hosts', 'utf8');
        const rebound = hosts
          .split('\n')
          .filter((line) => !line.includes(hostname))
          .concat(`127.0.0.1 ${hostname}`, '')
          .join('\n');
        writeFileSync('/etc/hosts', rebound);
      }
      return reply(response, 200, manifest, { 'Content-Type': manifestType });
    }
    if (resource === `blobs/${digest(config)}`) return reply(response, 200, config);
    if (resource === `blobs/${digest(compressed)}`) {
      if (repository === 'team/redirect') {
        return reply(response, 307, token, { Location: 'https://169.254.169.254/fixture' });
      }
      if (repository === 'team/bad-blob') return reply(response, 200, token);
      if (repository === 'team/timeout') return;
      if (repository === 'team/cancel') {
        writeFileSync('/root/fixture-cancel-active', '');
        return;
      }
      // Give the unprivileged probe time to inspect /proc during authenticated I/O.
      writeFileSync('/root/fixture-pull-active', '');
      setTimeout(() => reply(response, 200, compressed), 1200);
      return;
    }
    reply(response, 404, '');
  },
);
server.listen(443, process.env.OCI_FIXTURE_BIND, () => writeFileSync('/root/fixture-ready', ''));
