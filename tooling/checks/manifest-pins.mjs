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

const makefile = read('Makefile');
assert(makefile.includes(pins.containers.gitleaks), 'Makefile Gitleaks image does not match pins');
assert(/@sha256:[0-9a-f]{64}/.test(pins.containers.gitleaks), 'container image lacks a digest');
const postgresHarness = read('tests/integration/postgres.mjs');
assert(
  postgresHarness.includes('pins.containers.postgres'),
  'PostgreSQL harness must consume the manifest image pin',
);
assert(/@sha256:[0-9a-f]{64}/.test(pins.containers.postgres), 'PostgreSQL image lacks a digest');

const workspace = read('pnpm-workspace.yaml');
assert(workspace.includes('minimumReleaseAge: 10080'), 'pnpm seven-day release quarantine missing');
assert(workspace.includes('esbuild: true'), 'required esbuild lifecycle-script allowlist missing');

console.log('Manifest, dependency, toolchain, and container pins are consistent.');
