import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = readJson('tooling/pins.json');
const rootPackage = readJson('package.json');
const uiPackage = readJson('manager-ui/package.json');

function read(path) {
  return readFileSync(`${root}/${path}`, 'utf8');
}

function readJson(path) {
  return JSON.parse(read(path));
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function dependencyEntries(manifest) {
  return ['dependencies', 'devDependencies', 'optionalDependencies', 'peerDependencies'].flatMap(
    (field) =>
      Object.entries(manifest[field] ?? {}).map(([name, version]) => [name, version, field]),
  );
}

assert(rootPackage.private === true, 'root package must remain private');
assert(uiPackage.private === true, 'manager UI package must remain private');
assert(
  rootPackage.packageManager === pins.toolchains.pnpmPackageManager,
  'Corepack packageManager pin or integrity does not match tooling/pins.json',
);
assert(rootPackage.engines.node === pins.toolchains.node, 'root Node engine must be exact');
assert(rootPackage.engines.pnpm === pins.toolchains.pnpm, 'root pnpm engine must be exact');
assert(uiPackage.engines.node === pins.toolchains.node, 'UI Node engine must be exact');
assert(uiPackage.engines.pnpm === pins.toolchains.pnpm, 'UI pnpm engine must be exact');
assert(read('.node-version').trim() === pins.toolchains.node, '.node-version does not match pins');

const rustToolchain = read('rust-toolchain.toml');
assert(
  rustToolchain.includes(`channel = "${pins.toolchains.rust}"`),
  'Rust toolchain does not match pins',
);
assert(
  rustToolchain.includes('components = ["clippy", "rustfmt"]'),
  'Rust components are incomplete',
);

const cargoManifest = read('Cargo.toml');
assert(cargoManifest.includes('edition = "2024"'), 'Cargo workspace must use Edition 2024');
assert(
  cargoManifest.includes(`rust-version = "${pins.toolchains.rust}"`),
  'Cargo rust-version does not match pins',
);
for (const [name, pin] of Object.entries(pins.rustDependencies)) {
  assert(
    cargoManifest.includes(`${name} = { version = "=${pin.version}"`),
    `${name} exact Cargo pin does not match tooling/pins.json`,
  );
}

for (const [name, version, field] of [
  ...dependencyEntries(rootPackage),
  ...dependencyEntries(uiPackage),
]) {
  assert(
    /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version),
    `${name} in ${field} must use one exact version, received "${version}"`,
  );
  assert(
    pins.npmDependencies[name] === version,
    `${name}@${version} does not match tooling/pins.json`,
  );
}

const declaredNames = new Set(
  [...dependencyEntries(rootPackage), ...dependencyEntries(uiPackage)].map(([name]) => name),
);
for (const name of Object.keys(pins.npmDependencies)) {
  assert(declaredNames.has(name), `${name} is pinned but not declared in a package manifest`);
}

const shell = read('shell.nix');
assert(shell.includes(pins.nixpkgs.revision), 'shell.nix Nixpkgs revision does not match pins');
assert(shell.includes(pins.nixpkgs.sha256), 'shell.nix Nixpkgs hash does not match pins');
assert(
  shell.includes(`nodeVersion = "${pins.toolchains.node}"`),
  'shell.nix Node pin does not match',
);
assert(shell.includes('pkgs.actionlint'), 'shell.nix lacks the pinned workflow validator');
assert(shell.includes('pkgs.chromium'), 'shell.nix lacks the pinned browser engine');
assert(
  shell.includes('PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH'),
  'shell.nix does not expose the pinned browser to Playwright',
);

const makefile = read('Makefile');
assert(makefile.includes(pins.containers.gitleaks), 'Makefile Gitleaks image does not match pins');
for (const [name, image] of Object.entries(pins.containers)) {
  assert(/:[^@]+@sha256:[0-9a-f]{64}$/.test(image), `${name} container image lacks tag+digest`);
  assert(pins.containerMetadata[name], `${name} container metadata is missing`);
  assert(pins.containerMetadata[name].source.startsWith('https://'), `${name} source is invalid`);
  assert(pins.containerMetadata[name].license, `${name} license is missing`);
  assert(pins.containerMetadata[name].purpose, `${name} purpose is missing`);
}
for (const [name, tool] of Object.entries(pins.tools)) {
  assert(/^\d+(?:\.\d+){2,3}$/.test(tool.version), `${name} tool version is not exact`);
  assert(tool.source.startsWith('https://'), `${name} tool source is invalid`);
  assert(tool.license, `${name} tool license is missing`);
  assert(tool.purpose, `${name} tool purpose is missing`);
  assert(
    tool.sha256 || tool.nixpkgsRevision === pins.nixpkgs.revision,
    `${name} tool lacks checksums or the pinned Nixpkgs derivation`,
  );
  for (const [platform, digest] of Object.entries(tool.sha256 ?? {})) {
    assert(/^[0-9a-f]{64}$/.test(digest), `${name} ${platform} tool digest is invalid`);
  }
}
for (const [name, action] of Object.entries(pins.githubActions)) {
  assert(/^v?\d+(?:\.\d+){0,2}$/.test(action.version), `${name} action version is invalid`);
  assert(/^[0-9a-f]{40}$/.test(action.commit), `${name} action commit is not immutable`);
  assert(action.source.startsWith('https://github.com/'), `${name} action source is invalid`);
  assert(action.license, `${name} action license is missing`);
  assert(action.purpose, `${name} action purpose is missing`);
}
const postgresHarness = read('tests/integration/postgres.mjs');
assert(
  postgresHarness.includes('pins.containers.postgres'),
  'PostgreSQL harness must consume the manifest image pin',
);
assert(/@sha256:[0-9a-f]{64}/.test(pins.containers.postgres), 'PostgreSQL image lacks a digest');

const compose = read('deploy/compose/compose.yaml');
for (const name of ['postgres', 'traefik', 'wiremock']) {
  assert(compose.includes(pins.containers[name]), `Compose does not consume the ${name} pin`);
}
for (const [directory, name] of [
  ['manager-dev', 'rustDevelopment'],
  ['ui-dev', 'nodeDevelopment'],
  ['github-oauth-fake', 'nodeDevelopment'],
  ['s3-client', 'nodeDevelopment'],
  ['s3-dev', 'versitygw'],
]) {
  assert(
    read(`deploy/compose/images/${directory}/Dockerfile`).includes(pins.containers[name]),
    `${directory} does not consume the ${name} base-image pin`,
  );
}
assert(
  read('deploy/compose/images/manager-dev/Dockerfile').includes(pins.tools.watchexec.version),
  'Manager development image does not consume the Watchexec pin',
);

const workspace = read('pnpm-workspace.yaml');
assert(workspace.includes('minimumReleaseAge: 10080'), 'pnpm seven-day release quarantine missing');
assert(workspace.includes('esbuild: true'), 'required esbuild lifecycle-script allowlist missing');

console.log('Manifest, dependency, toolchain, and container pins are consistent.');
