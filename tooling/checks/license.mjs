import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));
const license = readFileSync(`${root}/LICENSE`);
const notice = readFileSync(`${root}/NOTICE`, 'utf8');

const digest = createHash('sha256').update(license).digest('hex');
if (digest !== pins.license.polyformShieldSha256) {
  throw new Error(
    `LICENSE checksum mismatch: expected ${pins.license.polyformShieldSha256}, got ${digest}`,
  );
}

if (notice !== `${pins.license.requiredNotice}\n`) {
  throw new Error(
    'NOTICE must contain exactly the approved required notice and one trailing newline',
  );
}

for (const manifestPath of ['package.json', 'manager-ui/package.json']) {
  const manifest = JSON.parse(readFileSync(`${root}/${manifestPath}`, 'utf8'));
  if (!manifest.license?.startsWith('SEE LICENSE IN ')) {
    throw new Error(`${manifestPath} must refer to the repository license file`);
  }
}

for (const manifestPath of ['crates/application/Cargo.toml', 'crates/domain/Cargo.toml']) {
  const manifest = readFileSync(`${root}/${manifestPath}`, 'utf8');
  if (!manifest.includes('license-file.workspace = true')) {
    throw new Error(`${manifestPath} must inherit the repository license file`);
  }
}

console.log(`PolyForm Shield 1.0.0 checksum verified: ${digest}`);
console.log(`Required notice verified: ${pins.license.requiredNotice}`);
