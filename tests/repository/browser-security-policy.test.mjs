import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';

const configUrl = new URL('../../manager-ui/svelte.config.js', import.meta.url);
const hooksUrl = new URL('../../manager-ui/src/hooks.server.ts', import.meta.url);
const universalHooksUrl = new URL('../../manager-ui/src/hooks.ts', import.meta.url);

test('production and development SvelteKit CSP remain intentionally distinct', async () => {
  const previous = process.env.NODE_ENV;
  try {
    process.env.NODE_ENV = 'production';
    const production = (await import(`${configUrl.href}?policy=production`)).default.kit.csp;
    process.env.NODE_ENV = 'development';
    const development = (await import(`${configUrl.href}?policy=development`)).default.kit.csp;

    assert.equal(production.mode, 'auto');
    assert.deepEqual(production.directives['frame-ancestors'], ['none']);
    assert.deepEqual(production.directives['script-src'], ['self']);
    assert.deepEqual(production.directives['style-src'], ['self']);
    assert.deepEqual(production.directives['connect-src'], ['self']);
    assert.equal(production.directives['upgrade-insecure-requests'], true);
    assert(!JSON.stringify(production).includes('unsafe-inline'));
    assert(!JSON.stringify(production).includes('unsafe-eval'));

    assert(development.directives['script-src'].includes('unsafe-eval'));
    assert(development.directives['style-src'].includes('unsafe-inline'));
    assert(development.directives['connect-src'].includes('ws://127.0.0.1:*'));
    assert.equal(development.directives['upgrade-insecure-requests'], undefined);
  } finally {
    if (previous === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = previous;
  }
});

test('the UI hook applies the complete baseline, exact Manager source, and no-store policy', async () => {
  const source = await readFile(hooksUrl, 'utf8');
  const universalSource = await readFile(universalHooksUrl, 'utf8');
  for (const header of [
    'cache-control',
    'cross-origin-opener-policy',
    'cross-origin-resource-policy',
    'permissions-policy',
    'referrer-policy',
    'strict-transport-security',
    'x-content-type-options',
    'x-frame-options',
    'x-xss-protection',
  ]) {
    assert(source.includes(`'${header}'`), `UI hook is missing ${header}`);
  }
  assert(source.includes("'max-age=31536000'"));
  assert(!source.includes('includeSubDomains'));
  assert(!source.includes('preload'));
  assert(source.includes('publicEnvironment.LINEX_PUBLIC_MANAGER_URL'));
  assert(source.includes("response.headers.set('cache-control', 'no-store')"));
  assert(universalSource.includes('export const reroute'));
  assert(universalSource.includes("url.pathname.startsWith('/_app/immutable/')"));
  assert(!source.includes("cache-control', 'public"));
});
