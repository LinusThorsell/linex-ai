import adapter from '@sveltejs/adapter-node';

const production = process.env.NODE_ENV === 'production';

const cspDirectives = {
  'default-src': ['self'],
  'base-uri': ['none'],
  'object-src': ['none'],
  'frame-ancestors': ['none'],
  'form-action': ['self'],
  'script-src': production ? ['self'] : ['self', 'unsafe-eval'],
  'style-src': production ? ['self'] : ['self', 'unsafe-inline'],
  'img-src': ['self'],
  'font-src': ['self'],
  'connect-src': production ? ['self'] : ['self', 'http://127.0.0.1:*', 'ws://127.0.0.1:*'],
  'manifest-src': ['self'],
  'media-src': ['self'],
  'worker-src': ['self'],
  'frame-src': ['none'],
  ...(production ? { 'upgrade-insecure-requests': true } : {}),
};

/** @type {import('@sveltejs/kit').Config} */
const config = {
  kit: {
    adapter: adapter(),
    env: {
      publicPrefix: 'LINEX_PUBLIC_',
    },
    csp: {
      mode: 'auto',
      directives: cspDirectives,
    },
  },
};

export default config;
