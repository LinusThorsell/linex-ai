import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));
const allowed = new Set(pins.license.allowedDependencyLicenses);

const report = JSON.parse(
  execFileSync('corepack', ['pnpm', 'licenses', 'list', '--json'], {
    cwd: root,
    encoding: 'utf8',
    env: { ...process.env, COREPACK_ENABLE_DOWNLOAD_PROMPT: '0' },
  }),
);

const licenseExpressions = Object.keys(report);
if (licenseExpressions.length === 0) {
  throw new Error('dependency license report was empty');
}

function identifiers(expression) {
  return expression
    .replaceAll('(', ' ')
    .replaceAll(')', ' ')
    .split(/\s+/)
    .filter((token) => token && !['AND', 'OR'].includes(token));
}

const rejected = licenseExpressions.filter((expression) =>
  identifiers(expression).some((identifier) => !allowed.has(identifier)),
);

if (rejected.length > 0) {
  throw new Error(`unapproved dependency license expression(s): ${rejected.sort().join(', ')}`);
}

console.log(`Dependency licenses verified: ${licenseExpressions.sort().join(', ')}`);
