import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join, relative } from 'node:path';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(`${root}/tooling/pins.json`, 'utf8'));
const expectedWorkspace = new Set([
  'linex-application',
  'linex-domain',
  'linex-manager',
  'linex-persistence-postgres',
  'linex-provider-github',
  'linex-provider-plane',
]);
const expectedCrateDirectories = [
  'application',
  'domain',
  'manager',
  'persistence-postgres',
  'provider-github',
  'provider-plane',
];
const cratesIoSource = 'registry+https://github.com/rust-lang/crates.io-index';
const forbiddenDependencyNames = new Set([
  'axum',
  'aws-sdk-s3',
  'ipnet',
  'octocrab',
  'reqwest',
  's3',
  'sqlx',
  'tokio',
  'tower',
  'tower-http',
  'tracing',
  'tracing-subscriber',
  'url',
  'utoipa',
]);

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function dependencyKey(dependency) {
  return `${dependency.name}:${dependency.kind ?? 'normal'}`;
}

function sorted(values) {
  return [...values].sort();
}

const forbiddenInnerSourcePatterns = [
  {
    name: 'environment access',
    pattern: /\bstd\s*::\s*env\b/,
  },
  {
    name: 'filesystem access',
    pattern: /\bstd\s*::\s*(?:fs|path)\b/,
  },
  {
    name: 'network or HTTP transport access',
    pattern: /\bstd\s*::\s*net\b/,
  },
  {
    name: 'process access',
    pattern: /\bstd\s*::\s*process\b/,
  },
  {
    name: 'grouped environment, filesystem, network, or process import',
    pattern: /\bstd\s*::\s*\{[^}]*\b(?:env|fs|net|path|process)\b[^}]*\}/s,
  },
  {
    name: 'aliased standard-library runtime access',
    pattern: /\b(?:use\s+std|extern\s+crate\s+std)\s+as\s+\w+/,
  },
  {
    name: 'transport, persistence, provider, runtime, or framework import',
    pattern:
      /\b(?:axum|aws_sdk_s3|ipnet|octocrab|reqwest|s3|sqlx|tokio|tower(?:_http)?|tracing(?:_subscriber)?|url|utoipa)\s*(?:::|;|\s+as\b)/,
  },
];

export function validateCrateDirectoryNames(names) {
  const actual = sorted(names);
  assert(
    JSON.stringify(actual) === JSON.stringify(expectedCrateDirectories),
    `crate directories must be exactly ${expectedCrateDirectories.join(', ')}; received ${actual.join(', ')}`,
  );
}

export function validateDomainSource(source, sourcePath = '<domain source>') {
  validateProviderNeutralSource(source, sourcePath);
  for (const forbidden of forbiddenInnerSourcePatterns) {
    assert(!forbidden.pattern.test(source), `${sourcePath} contains forbidden ${forbidden.name}`);
  }
  assert(
    !/\bzeroize\s*(?:::|;|\s+as\b)/.test(source),
    `${sourcePath} contains forbidden secret-memory implementation dependency`,
  );
}

export function validateApplicationSource(source, sourcePath = '<application source>') {
  validateProviderNeutralSource(source, sourcePath);
  for (const forbidden of forbiddenInnerSourcePatterns) {
    assert(!forbidden.pattern.test(source), `${sourcePath} contains forbidden ${forbidden.name}`);
  }
}

export function validateProviderNeutralSource(source, sourcePath = '<inner source>') {
  assert(
    !/\bserde_json\s*::\s*(?:Value|Map)|\b(?:Plane|GitHub|Hetzner|Codex|S3)\w*(?:Payload|Response|Request|Dto)\b/.test(
      source,
    ),
    `${sourcePath} contains provider payload or generic JSON dispatch types`,
  );
}

export function validateProductionTestIsolation(source, sourcePath = '<production source>') {
  assert(
    !/(?:tests\/contract\/providers|contract\/providers\/fake|provider_contracts\.rs)/.test(source),
    `${sourcePath} imports test-only behavioral provider support into production`,
  );
}

export function validateManagerSource(source, sourcePath = '<manager source>') {
  assert(
    !/\b(?:sqlx|PgPool|PgConnection|PgConnectOptions|Transaction\s*<\s*['"]?_,?\s*Postgres)\b/.test(
      source,
    ),
    `${sourcePath} contains PostgreSQL adapter implementation type`,
  );
  assert(
    !/\b(?:Admin)?ProjectAuthorityFacts(?:Factory)?\b|\.(?:recheck_)?(?:admin_)?project_authority\s*\(/.test(
      source,
    ),
    `${sourcePath} reaches behind the application project-authorization operation`,
  );
}

function functionBody(source, name, sourcePath) {
  const start = source.indexOf(`async fn ${name}(`);
  assert(start >= 0, `${sourcePath} must define async fn ${name}`);
  const opening = source.indexOf('{', start);
  assert(opening >= 0, `${sourcePath} has no body for async fn ${name}`);
  let depth = 0;
  for (let offset = opening; offset < source.length; offset += 1) {
    if (source[offset] === '{') depth += 1;
    if (source[offset] === '}') depth -= 1;
    if (depth === 0) return source.slice(opening, offset + 1);
  }
  throw new Error(`${sourcePath} has an unterminated body for async fn ${name}`);
}

export function validateManagerEntrypoint(source, sourcePath = '<manager entrypoint>') {
  const serve = functionBody(source, 'serve', sourcePath);
  assert(
    !/\b(?:MigrationConfig|MigrationDatabaseOptions|PostgresMigrator)\b|\.migrate\s*\(/.test(serve),
    `${sourcePath} serve path must never load migration credentials or invoke migrations`,
  );
}

export function validatePersistenceSource(source, sourcePath = '<persistence source>') {
  assert(
    !/\blinex_manager\s*(?:::|;|\s+as\b)/.test(source),
    `${sourcePath} contains forbidden Manager reverse dependency`,
  );
  assert(
    !/\bpub\s+(?!\()[^{;]*(?:PgPool|PgConnection|PgConnectOptions|Transaction\s*<)[^{;]*[{;]/s.test(
      source,
    ) && !/\bpub\s+use\s+sqlx\b/.test(source),
    `${sourcePath} exposes a raw SQLx/PostgreSQL type outside the adapter`,
  );
}

export function validatePersistenceContextSource(
  source,
  sourcePath = '<persistence context source>',
) {
  assert(
    /pub\(crate\)\s+async\s+fn\s+begin_tenant[\s\S]*?context:\s*TenantContext/.test(source),
    `${sourcePath} must require TenantContext for tenant transactions`,
  );
  assert(
    /pub\(crate\)\s+async\s+fn\s+begin_platform[\s\S]*?context:\s*PlatformAdminContext/.test(
      source,
    ),
    `${sourcePath} must require PlatformAdminContext for platform transactions`,
  );
  assert(
    !/Option\s*<\s*OrganizationId\s*>|\bis_admin\b|\badmin\s*:\s*bool\b/.test(source),
    `${sourcePath} must not use nullable tenant ownership or boolean administrator bypasses`,
  );
}

function validateSources(directory, validator) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    assert(!entry.isSymbolicLink(), `${relative(root, path)} must not be a symbolic link`);
    if (entry.isDirectory()) {
      validateSources(path, validator);
    } else if (entry.isFile() && entry.name.endsWith('.rs')) {
      validator(readFileSync(path, 'utf8'), relative(root, path));
    }
  }
}

export function findWorkspaceCycle(packages) {
  const workspaceNames = new Set(packages.map((pkg) => pkg.name));
  const graph = new Map(
    packages.map((pkg) => [
      pkg.name,
      pkg.dependencies
        .filter((dependency) => workspaceNames.has(dependency.name))
        .map((dependency) => dependency.name),
    ]),
  );
  const visiting = new Set();
  const visited = new Set();
  const path = [];

  function visit(name) {
    if (visiting.has(name)) {
      const start = path.indexOf(name);
      return [...path.slice(start), name];
    }
    if (visited.has(name)) return null;

    visiting.add(name);
    path.push(name);
    for (const dependency of graph.get(name) ?? []) {
      const cycle = visit(dependency);
      if (cycle) return cycle;
    }
    path.pop();
    visiting.delete(name);
    visited.add(name);
    return null;
  }

  for (const name of sorted(graph.keys())) {
    const cycle = visit(name);
    if (cycle) return cycle;
  }
  return null;
}

function expectedDependenciesFor(crateName) {
  const expected = [];
  if (crateName === 'linex-application') {
    expected.push({
      name: 'linex-domain',
      kind: 'normal',
      version: '0.1.0',
      defaultFeatures: true,
      features: [],
      path: true,
    });
  }
  if (crateName === 'linex-manager') {
    for (const name of [
      'linex-application',
      'linex-domain',
      'linex-persistence-postgres',
      'linex-provider-github',
      'linex-provider-plane',
    ]) {
      expected.push({
        name,
        kind: 'normal',
        version: '0.1.0',
        defaultFeatures: true,
        features: [],
        path: true,
      });
    }
  }
  if (crateName === 'linex-persistence-postgres') {
    for (const name of ['linex-application', 'linex-domain']) {
      expected.push({
        name,
        kind: 'normal',
        version: '0.1.0',
        defaultFeatures: true,
        features: [],
        path: true,
      });
    }
  }
  if (['linex-provider-github', 'linex-provider-plane'].includes(crateName)) {
    for (const name of ['linex-application', 'linex-domain']) {
      expected.push({
        name,
        kind: 'normal',
        version: '0.1.0',
        defaultFeatures: true,
        features: [],
        path: true,
      });
    }
  }
  for (const [name, pin] of Object.entries(pins.rustDependencies)) {
    if (pin.crates.includes(crateName)) {
      expected.push({
        name,
        ...pin,
        features: pin.featureSets?.[crateName] ?? pin.features,
        kind: pin.kinds?.[crateName] ?? pin.kind,
        path: false,
      });
    }
  }
  return expected;
}

export function validateMetadata(metadata) {
  const memberIds = new Set(metadata.workspace_members);
  const packages = metadata.packages.filter((pkg) => memberIds.has(pkg.id));
  const names = new Set(packages.map((pkg) => pkg.name));

  assert(
    names.size === expectedWorkspace.size &&
      [...expectedWorkspace].every((name) => names.has(name)),
    `workspace members must be exactly ${sorted(expectedWorkspace).join(', ')}; received ${sorted(names).join(', ')}`,
  );

  const domain = packages.find((pkg) => pkg.name === 'linex-domain');
  const application = packages.find((pkg) => pkg.name === 'linex-application');
  const manager = packages.find((pkg) => pkg.name === 'linex-manager');
  assert(
    !domain.dependencies.some((dependency) =>
      ['linex-application', 'linex-manager', 'linex-persistence-postgres'].includes(
        dependency.name,
      ),
    ),
    'linex-domain must not depend on linex-application, linex-manager, or linex-persistence-postgres',
  );
  assert(
    !application.dependencies.some((dependency) =>
      ['linex-manager', 'linex-persistence-postgres'].includes(dependency.name),
    ),
    'linex-application must not depend on linex-manager or linex-persistence-postgres',
  );
  const persistence = packages.find((pkg) => pkg.name === 'linex-persistence-postgres');
  assert(
    persistence.dependencies.some((dependency) => dependency.name === 'linex-application') &&
      persistence.dependencies.some((dependency) => dependency.name === 'linex-domain') &&
      !persistence.dependencies.some((dependency) => dependency.name === 'linex-manager'),
    'linex-persistence-postgres must depend inward on application/domain and never Manager',
  );
  assert(
    ['linex-application', 'linex-domain', 'linex-persistence-postgres'].every((name) =>
      manager.dependencies.some((dependency) => dependency.name === name),
    ),
    'linex-manager must depend on the approved application, domain, and persistence crates',
  );

  const cycle = findWorkspaceCycle(packages);
  assert(!cycle, `workspace dependency cycle detected: ${cycle?.join(' -> ')}`);

  for (const pkg of packages) {
    assert(pkg.version === '0.1.0', `${pkg.name} must inherit workspace version 0.1.0`);
    assert(pkg.edition === '2024', `${pkg.name} must use Rust Edition 2024`);
    assert(pkg.rust_version === pins.toolchains.rust, `${pkg.name} must pin Rust 1.98.1`);
    assert(pkg.source === null, `${pkg.name} must be a local workspace package`);
    const libraryTargets = pkg.targets.filter((target) => target.kind.includes('lib'));
    assert(libraryTargets.length === 1, `${pkg.name} must expose exactly one library target`);
    const binaryTargets = pkg.targets.filter((target) => target.kind.includes('bin'));
    if (pkg.name === 'linex-manager') {
      assert(binaryTargets.length === 1, 'linex-manager must expose exactly one binary target');
    } else {
      assert(binaryTargets.length === 0, `${pkg.name} must not expose a binary target`);
    }
    assert(
      libraryTargets[0].crate_types.length === 1 && libraryTargets[0].crate_types[0] === 'lib',
      `${pkg.name} must be a library crate`,
    );

    const expected = expectedDependenciesFor(pkg.name);
    for (const dependency of pkg.dependencies) {
      if (['linex-domain', 'linex-application'].includes(pkg.name)) {
        assert(
          !forbiddenDependencyNames.has(dependency.name),
          `${pkg.name} has forbidden dependency ${dependency.name}`,
        );
      }
      assert(
        dependency.kind !== 'build',
        `${pkg.name} must not use build dependency ${dependency.name}`,
      );
      assert(
        dependency.target === null,
        `${pkg.name} must not use target-specific dependency ${dependency.name}`,
      );
      assert(
        dependency.optional === false,
        `${pkg.name} must not use optional dependency ${dependency.name}`,
      );
    }
    const expectedKeys = sorted(expected.map(dependencyKey));
    const actualKeys = sorted(pkg.dependencies.map(dependencyKey));
    assert(
      JSON.stringify(actualKeys) === JSON.stringify(expectedKeys),
      `${pkg.name} dependencies must be exactly ${expectedKeys.join(', ')}; received ${actualKeys.join(', ')}`,
    );

    for (const dependency of pkg.dependencies) {
      const approved = expected.find(
        (candidate) => dependencyKey(candidate) === dependencyKey(dependency),
      );
      assert(approved, `${pkg.name} dependency ${dependencyKey(dependency)} is not allowlisted`);
      assert(
        dependency.req === `=${approved.version}`,
        `${pkg.name} dependency ${dependency.name} must be pinned to =${approved.version}`,
      );
      assert(
        dependency.uses_default_features === approved.defaultFeatures,
        `${pkg.name} dependency ${dependency.name} default-feature policy changed`,
      );
      assert(
        JSON.stringify(sorted(dependency.features)) === JSON.stringify(sorted(approved.features)),
        `${pkg.name} dependency ${dependency.name} features must be ${sorted(approved.features).join(', ')}`,
      );
      if (approved.path) {
        assert(
          dependency.source === null && dependency.path,
          `${dependency.name} must be a local path dependency`,
        );
      } else {
        assert(
          dependency.source === cratesIoSource,
          `${pkg.name} dependency ${dependency.name} must come from crates.io`,
        );
      }
    }
  }
}

export function checkRepository() {
  validateCrateDirectoryNames(readdirSync(`${root}/crates`));
  validateSources(`${root}/crates/domain/src`, validateDomainSource);
  validateSources(`${root}/crates/application/src`, validateApplicationSource);
  validateSources(`${root}/crates/manager/src`, validateManagerSource);
  validateSources(`${root}/crates/persistence-postgres/src`, validatePersistenceSource);
  for (const directory of expectedCrateDirectories) {
    validateSources(`${root}/crates/${directory}/src`, validateProductionTestIsolation);
  }
  validateManagerEntrypoint(
    readFileSync(`${root}/crates/manager/src/main.rs`, 'utf8'),
    'crates/manager/src/main.rs',
  );
  validatePersistenceContextSource(
    readFileSync(`${root}/crates/persistence-postgres/src/context.rs`, 'utf8'),
    'crates/persistence-postgres/src/context.rs',
  );
  const metadata = JSON.parse(
    execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], {
      cwd: root,
      encoding: 'utf8',
    }),
  );
  validateMetadata(metadata);
  console.log('Rust workspace graph, dependency pins, features, sources, and cycles verified.');
}

if (process.argv[1] === fileURLToPath(import.meta.url)) checkRepository();
