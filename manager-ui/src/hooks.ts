import type { Reroute } from '@sveltejs/kit';

// Adapter-node serves existing client assets before SvelteKit. Only a missing
// immutable asset reaches this hook, where rerouting avoids SvelteKit's
// internal revalidation-cached `/_app` 404 and lets the server handle hook
// apply no-store.
export const reroute: Reroute = ({ url }) =>
  url.pathname.startsWith('/_app/immutable/') ? '/__linex_missing_immutable_asset__' : undefined;
