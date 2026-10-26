import { env as privateEnvironment } from '$env/dynamic/private';
import { env as publicEnvironment } from '$env/dynamic/public';
import type { Handle } from '@sveltejs/kit';

// Some Chromium builds omit Web Share and warn about this valid directive.
// Keep its empty allowlist for browsers that implement it (ADR-0010).
const permissionsPolicy =
  'accelerometer=(), autoplay=(), camera=(), display-capture=(), encrypted-media=(), fullscreen=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), midi=(), payment=(), picture-in-picture=(), publickey-credentials-get=(), screen-wake-lock=(), usb=(), web-share=(), xr-spatial-tracking=()';
const fallbackManagerUrl = 'http://127.0.0.1:8080';

function managerOrigin(): string {
  const configured = publicEnvironment.LINEX_PUBLIC_MANAGER_URL || fallbackManagerUrl;
  let parsed: URL;
  try {
    parsed = new URL(configured);
  } catch {
    throw new Error('LINEX_PUBLIC_MANAGER_URL must be an absolute HTTP(S) origin');
  }
  if (
    !['http:', 'https:'].includes(parsed.protocol) ||
    parsed.username ||
    parsed.password ||
    parsed.pathname !== '/' ||
    parsed.search ||
    parsed.hash
  ) {
    throw new Error('LINEX_PUBLIC_MANAGER_URL must be an absolute HTTP(S) origin');
  }
  return parsed.origin;
}

function allowManagerConnections(policy: string, origin: string): string {
  let found = false;
  const directives = policy.split(';').map((directive) => {
    const parts = directive.trim().split(/\s+/);
    if (parts[0] !== 'connect-src') return directive.trim();
    found = true;
    if (!parts.includes(origin)) parts.push(origin);
    return parts.join(' ');
  });
  if (!found) directives.push(`connect-src 'self' ${origin}`);
  return directives.filter(Boolean).join('; ');
}

const configuredManagerOrigin = managerOrigin();

export const handle: Handle = async ({ event, resolve }) => {
  const response = await resolve(event);
  response.headers.set('cache-control', 'no-store');
  const contentSecurityPolicy = response.headers.get('content-security-policy');
  if (contentSecurityPolicy) {
    response.headers.set(
      'content-security-policy',
      allowManagerConnections(contentSecurityPolicy, configuredManagerOrigin),
    );
  }
  response.headers.set('cross-origin-opener-policy', 'same-origin');
  response.headers.set('cross-origin-resource-policy', 'same-site');
  response.headers.set('permissions-policy', permissionsPolicy);
  response.headers.set('referrer-policy', 'no-referrer');
  response.headers.set('x-content-type-options', 'nosniff');
  response.headers.set('x-frame-options', 'DENY');
  response.headers.set('x-xss-protection', '0');
  if (privateEnvironment.LINEX_ENVIRONMENT === 'production') {
    response.headers.set('strict-transport-security', 'max-age=31536000');
  } else {
    response.headers.delete('strict-transport-security');
  }
  return response;
};
