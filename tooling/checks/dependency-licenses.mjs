import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));
const allowed = new Set(pins.license.allowedDependencyLicenses);
const allowedInfrastructure = new Set(pins.license.allowedInfrastructureLicenses);
const metadataBufferBytes = 32 * 1024 * 1024;

for (const [kind, entries] of [
  ['container', pins.containerMetadata],
  ['tool', pins.tools],
  ['GitHub Action', pins.githubActions],
]) {
  for (const [name, metadata] of Object.entries(entries)) {
    if (!allowedInfrastructure.has(metadata.license)) {
      throw new Error(
        `${kind} ${name} has an unapproved infrastructure license: ${metadata.license}`,
      );
    }
  }
}

const pnpmReport = JSON.parse(
  execFileSync('corepack', ['pnpm', 'licenses', 'list', '--json'], {
    cwd: root,
    encoding: 'utf8',
    env: { ...process.env, COREPACK_ENABLE_DOWNLOAD_PROMPT: '0' },
    maxBuffer: metadataBufferBytes,
  }),
);

const pnpmLicenseExpressions = Object.keys(pnpmReport);
if (pnpmLicenseExpressions.length === 0) {
  throw new Error('dependency license report was empty');
}

function hasApprovedLicenseChoice(expression) {
  // Cargo permits the historical `MIT/Apache-2.0` dual-license spelling in
  // published metadata; it has the same alternative-license meaning as OR.
  const canonical = expression.replaceAll('/', ' OR ');
  const tokens = canonical.match(/\(|\)|AND|OR|WITH|[^\s()]+/g) ?? [];
  let index = 0;

  function primary() {
    if (tokens[index] === '(') {
      index += 1;
      const result = orExpression();
      if (tokens[index] !== ')') throw new Error(`invalid SPDX expression: ${expression}`);
      index += 1;
      return result;
    }
    const identifier = tokens[index];
    if (!identifier || ['AND', 'OR', 'WITH', ')'].includes(identifier)) {
      throw new Error(`invalid SPDX expression: ${expression}`);
    }
    index += 1;
    let result = allowed.has(identifier);
    if (tokens[index] === 'WITH') {
      index += 1;
      const exception = tokens[index];
      if (!exception || ['AND', 'OR', 'WITH', '(', ')'].includes(exception)) {
        throw new Error(`invalid SPDX expression: ${expression}`);
      }
      index += 1;
      result &&= allowed.has(exception);
    }
    return result;
  }

  function andExpression() {
    let result = primary();
    while (tokens[index] === 'AND') {
      index += 1;
      result = primary() && result;
    }
    return result;
  }

  function orExpression() {
    let result = andExpression();
    while (tokens[index] === 'OR') {
      index += 1;
      result = andExpression() || result;
    }
    return result;
  }

  const result = orExpression();
  if (index !== tokens.length) throw new Error(`invalid SPDX expression: ${expression}`);
  return result;
}

const rejectedPnpm = pnpmLicenseExpressions.filter(
  (expression) => !hasApprovedLicenseChoice(expression),
);

if (rejectedPnpm.length > 0) {
  throw new Error(
    `unapproved pnpm dependency license expression(s): ${rejectedPnpm.sort().join(', ')}`,
  );
}

const cargoMetadata = JSON.parse(
  execFileSync('cargo', ['metadata', '--locked', '--format-version', '1'], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: metadataBufferBytes,
  }),
);
const workspaceIds = new Set(cargoMetadata.workspace_members);
const cargoDependencies = cargoMetadata.packages.filter((pkg) => !workspaceIds.has(pkg.id));
if (cargoDependencies.length === 0) throw new Error('Cargo dependency license report was empty');

const rejectedCargo = cargoDependencies.filter(
  (pkg) => !pkg.license || !hasApprovedLicenseChoice(pkg.license),
);
if (rejectedCargo.length > 0) {
  throw new Error(
    `unapproved Cargo dependency license(s): ${rejectedCargo
      .map((pkg) => `${pkg.name}@${pkg.version} (${pkg.license ?? 'missing'})`)
      .sort()
      .join(', ')}`,
  );
}

const cratesIoSource = 'registry+https://github.com/rust-lang/crates.io-index';
const rejectedSources = cargoDependencies.filter((pkg) => pkg.source !== cratesIoSource);
if (rejectedSources.length > 0) {
  throw new Error(
    `Cargo dependencies must resolve from crates.io: ${rejectedSources
      .map((pkg) => `${pkg.name}@${pkg.version} (${pkg.source})`)
      .sort()
      .join(', ')}`,
  );
}

for (const [name, pin] of Object.entries(pins.rustDependencies)) {
  const pkg = cargoDependencies.find(
    (candidate) => candidate.name === name && candidate.version === pin.version,
  );
  if (!pkg) throw new Error(`pinned Cargo dependency was not resolved: ${name}@${pin.version}`);
  if (pkg.license !== pin.license) {
    throw new Error(`${name}@${pin.version} license changed from ${pin.license} to ${pkg.license}`);
  }
  if (pkg.repository !== pin.repository) {
    throw new Error(
      `${name}@${pin.version} repository changed from ${pin.repository} to ${pkg.repository}`,
    );
  }
}

console.log(`pnpm dependency licenses verified: ${pnpmLicenseExpressions.sort().join(', ')}`);
console.log(
  `Cargo dependency licenses and crates.io provenance verified for ${cargoDependencies.length} packages.`,
);
console.log('Container, development-tool, and GitHub Action licenses verified.');
