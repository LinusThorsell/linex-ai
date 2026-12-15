import { randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, chmodSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const pins = JSON.parse(readFileSync(join(root, 'tooling/pins.json'), 'utf8'));
const image = pins.containers.postgres;
const contractShards = {
  schema: ['2_2', '2_3', '2_4', '2_5'],
  plane: ['3_2'],
  'plane-admission': ['3_2_admission'],
  'plane-recovery': ['3_2_recovery'],
  'plane-plans': ['3_2_plans'],
  providers: ['3_3', '5_1'],
  'github-discovery': ['3_3_1', '3_3_1_upgrade'],
  projects: ['3_4', '3_5'],
  setup: ['3_6'],
  'ingestion-delivery': ['3_6_ingestion_delivery'],
  'ingestion-lifecycle': ['3_6_ingestion_lifecycle'],
  refresh: ['3_6_refresh'],
  credentials: ['5_3', '5_3_upgrade', '5_4', '5_4_upgrade', '5_5', '5_6'],
  workflow: ['4_1', '4_3', '4_4'],
  'workflow-http': ['4_5', '4_6'],
};
const suffix = randomBytes(6).toString('hex');
const container = `linex-m14-postgres-${suffix}`;
const network = `linex-m14-network-${suffix}`;
const database = `linex_m14_${suffix}`;
const migrationRole = `linex_migrator_${suffix}`;
const runtimeRole = `linex_manager_${suffix}`;
const adminPassword = `admin_${randomBytes(18).toString('hex')}`;
const migrationPassword = `migration_${randomBytes(18).toString('hex')}`;
const runtimePassword = `runtime_${randomBytes(18).toString('hex')}`;
const attackerPassword = `attacker_${randomBytes(18).toString('hex')}`;
const canaries = [adminPassword, migrationPassword, runtimePassword, attackerPassword];
canaries.push('synthetic-plane-vertical-key-canary');
canaries.push('synthetic-github-vertical-code-canary', 'synthetic-restricted-completion-receipt');
canaries.push('synthetic-plane-ingress-discovery-key', 'synthetic-plane-vertical-signing-secret');
canaries.push('synthetic-key-lifecycle-old-writer-canary');
canaries.push(
  'synthetic-codex-vertical-api-canary-XE78',
  'synthetic-codex-vertical-bundle-canary',
  'DEMO-5879',
  'synthetic-initial-chatgpt-credential-canary',
  'synthetic-refresh-material-a-canary',
  'synthetic-refresh-material-b-canary',
  'synthetic-project-secret-rotation-canary',
  'synthetic-stage-secondary-canary',
  'synthetic-stage-replacement-canary',
  'synthetic-http-project-secret-only-once',
  'synthetic-http-registry-password-once',
  'synthetic-check-credential-NH83',
);
const abandoned83647b5Checksums = [
  '127611e3d2c0f085ab380de5c00c1ab8c1cbb937754026b951e09b441e7ce7c56220f439707f27f99c4df2f85c8e2efb',
  '9d86200c98bae16e33737c87d1fbace0c10202b31ef9fdb9259cd482a69edef356b96e0f91b13dbd1b1f3937141ca924',
  '77231ea9ae3160a549ca31b93b8696fa727522b1b0611ad23fc4e96cf42156e270c57e267a07a0d3285206f8e0193ca4',
  '0914ead198accb5c7cf51cfd0aaf34e359bf81ce2a3a06673967ce7a3af45fad33f047b3a12842d69e8cddc3c17b32b9',
  '19cbb9c6c017f62c8c9c44a02529eb7cbec46c014f0e6944564967968631c615904b9fae6bb070641975d628a108c18b',
  '944a58ba4f35e91db61477bc1a9b98789156df061710bc274b7fd7528737b9028d010a3fc7a096558d4704f49e439ea7',
  'b99c0515fb4242c2013d8cfeb43e613bb7ec234afe758bc8b2a86e88d858f996ca5e49f1b320084838b4f7262d3ffa46',
  '7eb9a672d65ef6d239ffd69365e7c911e4dbaa36b7a23315e3b1adbcbd0584013f7e80a3fdc81d995f88b3d2361b3cc5',
];
const temporary = mkdtempSync(join(tmpdir(), 'linex-m14-postgres-'));
let containerCreated = false;
let networkCreated = false;
let serving;

function fail(message) {
  throw new Error(message);
}

function cleanOutput(output) {
  let cleaned = output;
  for (const canary of canaries) cleaned = cleaned.replaceAll(canary, '[REDACTED]');
  return cleaned;
}

function assertNoCanary(output, context) {
  if (canaries.some((canary) => output.includes(canary))) {
    fail(`${context} exposed a synthetic credential canary`);
  }
}

function failWithServeOutput(message, output) {
  const combined = output.join('');
  assertNoCanary(combined, 'Manager serve output');
  const detail = cleanOutput(combined).trim().slice(-4000);
  fail(detail ? `${message}: ${detail}` : message);
}

function runBounded(program, args, options) {
  const seconds = (options.timeout ?? 120_000) / 1000;
  // Cargo can leave a test binary holding the output pipes after Cargo exits.
  // Give the whole process group the same deadline, including nested fixtures.
  return spawnSync('timeout', ['--kill-after=5s', `${seconds}s`, program, ...args], {
    cwd: root,
    encoding: 'utf8',
    input: options.input,
    env: options.env ?? process.env,
    maxBuffer: 16 * 1024 * 1024,
  });
}

function exceededDeadline(result) {
  return result.status === 124 || result.signal === 'SIGKILL';
}

function run(program, args, options = {}) {
  const result = runBounded(program, args, options);
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  assertNoCanary(output, `${program} ${args[0] ?? ''}`);
  if (result.error || result.status !== 0) {
    const detail = options.sensitive ? '' : `: ${cleanOutput(output).trim().slice(-4000)}`;
    const failure = exceededDeadline(result) ? 'timed out' : 'failed';
    fail(`${program} ${args[0] ?? ''} ${failure}${detail}`);
  }
  return result.stdout.trim();
}

function runExpectFailure(program, args, options = {}) {
  const result = runBounded(program, args, options);
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  assertNoCanary(output, `${program} ${args[0] ?? ''} failure`);
  if (
    result.error ||
    result.status === null ||
    result.status === 0 ||
    (result.status >= 124 && result.status <= 127)
  ) {
    fail(`${program} ${args[0] ?? ''} unexpectedly succeeded or could not run`);
  }
  return output;
}

function psql(databaseName, sql) {
  return run(
    'docker',
    [
      'exec',
      '-i',
      container,
      'psql',
      '-X',
      '-tA',
      '-v',
      'ON_ERROR_STOP=1',
      '-U',
      'postgres',
      '-d',
      databaseName,
    ],
    { input: sql, sensitive: true },
  );
}

function psqlPlanFixture(databaseName, sql) {
  return run(
    'docker',
    [
      'exec',
      '-i',
      container,
      'psql',
      '-X',
      '-tA',
      '-v',
      'ON_ERROR_STOP=1',
      '-U',
      'postgres',
      '-d',
      databaseName,
    ],
    { input: sql },
  );
}

function psqlAs(databaseName, role, password, sql) {
  return run(
    'docker',
    [
      'exec',
      '-i',
      '--env',
      `PGPASSWORD=${password}`,
      container,
      'psql',
      '-X',
      '-tA',
      '-v',
      'ON_ERROR_STOP=1',
      '-h',
      'localhost',
      '-U',
      role,
      '-d',
      databaseName,
    ],
    { input: sql, sensitive: true },
  );
}

function assertIndexPlan(name, sql, indexes, forbidden = []) {
  const plan = psql(database, `EXPLAIN (COSTS OFF) ${sql};\n`);
  for (const index of indexes) {
    if (!plan.includes(index)) fail(`${name} did not select ${index}: ${plan}`);
  }
  for (const node of forbidden) {
    if (plan.includes(node)) fail(`${name} unexpectedly selected ${node}: ${plan}`);
  }
  return plan;
}

async function assertReadiness(port, expectedStatus, context) {
  const response = await fetch(`http://127.0.0.1:${port}/health/ready`);
  const body = await response.text();
  const expectedBody = expectedStatus === 200 ? '{"status":"ready"}' : '{"status":"not_ready"}';
  assertNoCanary(body, `${context} readiness response`);
  if (response.status !== expectedStatus || body !== expectedBody) {
    fail(`${context} returned readiness ${response.status} ${body}`);
  }
}

function setLinexOwner(owner) {
  psql(
    database,
    `
ALTER TABLE linex._sqlx_migrations OWNER TO ${owner};
ALTER TABLE linex.users OWNER TO ${owner};
ALTER TABLE linex.organizations OWNER TO ${owner};
ALTER TABLE linex.github_identities OWNER TO ${owner};
ALTER TABLE linex.github_verified_emails OWNER TO ${owner};
ALTER TABLE linex.oauth_authorization_attempts OWNER TO ${owner};
ALTER TABLE linex.oauth_completion_results OWNER TO ${owner};
ALTER TABLE linex.sessions OWNER TO ${owner};
ALTER TABLE linex.oauth_rate_limit_buckets OWNER TO ${owner};
ALTER TABLE linex.organization_memberships OWNER TO ${owner};
ALTER TABLE linex.audit_events OWNER TO ${owner};
ALTER TABLE linex.platform_idempotency_records OWNER TO ${owner};
ALTER TABLE linex.organization_idempotency_records OWNER TO ${owner};
ALTER TABLE linex.projects OWNER TO ${owner};
ALTER TABLE linex.project_role_assignments OWNER TO ${owner};
ALTER FUNCTION linex.try_uuid_v7(text) OWNER TO ${owner};
ALTER FUNCTION linex.context_organization_id() OWNER TO ${owner};
ALTER FUNCTION linex.context_user_id() OWNER TO ${owner};
ALTER FUNCTION linex.context_is_valid() OWNER TO ${owner};
ALTER FUNCTION linex.can_access_organization(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.current_user_is_member(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.context_bootstrap_operation() OWNER TO ${owner};
ALTER FUNCTION linex.current_user_is_owner(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.current_user_has_project_access(uuid, uuid) OWNER TO ${owner};
ALTER FUNCTION linex.context_user_is_active() OWNER TO ${owner};
ALTER FUNCTION linex.context_can_access_user(uuid) OWNER TO ${owner};
ALTER SCHEMA linex OWNER TO ${owner};
`,
  );
}

function generateCertificates() {
  const rootKey = join(temporary, 'root.key');
  const rootCertificate = join(temporary, 'root.crt');
  const intermediateKey = join(temporary, 'intermediate.key');
  const intermediateRequest = join(temporary, 'intermediate.csr');
  const intermediateCertificate = join(temporary, 'intermediate.crt');
  const serverKey = join(temporary, 'server.key');
  const serverRequest = join(temporary, 'server.csr');
  const serverCertificate = join(temporary, 'server-leaf.crt');
  const serverChain = join(temporary, 'server.crt');
  const badRoot = join(temporary, 'unknown-root.crt');
  const intermediateExtensions = join(temporary, 'intermediate.ext');
  const serverExtensions = join(temporary, 'server.ext');
  writeFileSync(
    intermediateExtensions,
    'basicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\n',
  );
  writeFileSync(
    serverExtensions,
    'basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n',
  );
  run('openssl', [
    'req',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-sha256',
    '-days',
    '2',
    '-subj',
    '/CN=Linex M1.4 Test Root',
    '-keyout',
    rootKey,
    '-out',
    rootCertificate,
  ]);
  run('openssl', [
    'req',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-sha256',
    '-subj',
    '/CN=Linex M1.4 Test Intermediate',
    '-keyout',
    intermediateKey,
    '-out',
    intermediateRequest,
  ]);
  run('openssl', [
    'x509',
    '-req',
    '-sha256',
    '-days',
    '2',
    '-in',
    intermediateRequest,
    '-CA',
    rootCertificate,
    '-CAkey',
    rootKey,
    '-CAcreateserial',
    '-extfile',
    intermediateExtensions,
    '-out',
    intermediateCertificate,
  ]);
  run('openssl', [
    'req',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-sha256',
    '-subj',
    '/CN=localhost',
    '-keyout',
    serverKey,
    '-out',
    serverRequest,
  ]);
  run('openssl', [
    'x509',
    '-req',
    '-sha256',
    '-days',
    '2',
    '-in',
    serverRequest,
    '-CA',
    intermediateCertificate,
    '-CAkey',
    intermediateKey,
    '-CAcreateserial',
    '-extfile',
    serverExtensions,
    '-out',
    serverCertificate,
  ]);
  run('openssl', [
    'req',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-sha256',
    '-days',
    '2',
    '-subj',
    '/CN=Unknown Linex Test Root',
    '-keyout',
    join(temporary, 'unknown-root.key'),
    '-out',
    badRoot,
  ]);
  writeFileSync(
    serverChain,
    `${readFileSync(serverCertificate, 'utf8')}${readFileSync(intermediateCertificate, 'utf8')}`,
  );
  chmodSync(serverKey, 0o600);
  return { rootCertificate, badRoot, serverKey, serverChain };
}

async function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close(() => resolve(address.port));
    });
  });
}

async function waitForPostgres() {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    const result = runBounded('docker', ['exec', container, 'pg_isready', '-U', 'postgres'], {
      timeout: 5_000,
    });
    if (result.status === 0) return;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  fail('PostgreSQL did not become ready within 60 seconds');
}

function publishedPostgresPort() {
  const binding = run('docker', ['port', container, '5432/tcp']);
  const port = Number(binding.slice(binding.lastIndexOf(':') + 1));
  if (!Number.isInteger(port) || port <= 0) fail('Docker did not publish a PostgreSQL port');
  return port;
}

async function waitForHttp(port, process, output) {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    if (process.exitCode !== null) {
      const outcome = process.signalCode
        ? `signal ${process.signalCode}`
        : `exit ${process.exitCode}`;
      failWithServeOutput(`Manager stopped during startup with ${outcome}`, output);
    }
    try {
      const live = await fetch(`http://127.0.0.1:${port}/health/live`, {
        signal: AbortSignal.timeout(3_000),
      });
      if (live.status === 200) return;
    } catch {
      // The process may still be compiling or binding.
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  failWithServeOutput(
    'Manager did not become live within 30 seconds after its build completed',
    output,
  );
}

async function stopServe() {
  if (!serving || serving.exitCode !== null) return;
  serving.kill('SIGTERM');
  await Promise.race([
    new Promise((resolve) => serving.once('exit', resolve)),
    new Promise((resolve) => setTimeout(resolve, 5_000)),
  ]);
  if (serving.exitCode === null) serving.kill('SIGKILL');
}

function cleanup() {
  const failures = [];
  if (containerCreated) {
    const result = runBounded('docker', ['rm', '--force', container], { timeout: 30_000 });
    if (result.error || result.status !== 0) failures.push(`container ${container}`);
    containerCreated = false;
  }
  if (networkCreated) {
    const result = runBounded('docker', ['network', 'rm', network], { timeout: 30_000 });
    if (result.error || result.status !== 0) failures.push(`network ${network}`);
    networkCreated = false;
  }
  try {
    rmSync(temporary, { recursive: true, force: true });
  } catch {
    failures.push('temporary test directory');
  }
  if (failures.length > 0) fail(`exact cleanup failed for ${failures.join(', ')}`);
}

for (const signal of ['SIGINT', 'SIGTERM']) {
  process.once(signal, async () => {
    await stopServe();
    cleanup();
    process.exit(128 + (signal === 'SIGINT' ? 2 : 15));
  });
}

function assertPersistedCredentialConfidentiality(targetDatabase, { github = true } = {}) {
  // Inspect every persisted application row as the disposable database owner,
  // including forced-RLS audit/history rows. Check plaintext and bytea encoding
  // without emitting row contents or the synthetic credential on failure.
  psql(
    targetDatabase,
    `
DO $fixture$
DECLARE relation record; exposed boolean; canary text;
BEGIN
  FOR relation IN SELECT tablename FROM pg_catalog.pg_tables WHERE schemaname='linex' LOOP
    FOREACH canary IN ARRAY ARRAY['synthetic-plane-vertical-key-canary','synthetic-github-vertical-code-canary',
        'synthetic-plane-ingress-discovery-key','synthetic-plane-vertical-signing-secret','synthetic-key-lifecycle-old-writer-canary',
        'synthetic-codex-vertical-api-canary-XE78', 'synthetic-codex-vertical-bundle-canary', 'DEMO-5879'] LOOP
      EXECUTE format('SELECT EXISTS (SELECT 1 FROM linex.%I r WHERE strpos(to_jsonb(r)::text,$1)>0 OR strpos(to_jsonb(r)::text,$2)>0)', relation.tablename)
        INTO exposed USING canary, encode(convert_to(canary,'UTF8'),'hex');
      IF exposed THEN RAISE EXCEPTION 'plaintext credential persisted in fixture'; END IF;
    END LOOP;
  END LOOP;
  IF NOT EXISTS (SELECT 1 FROM linex.plane_credential_versions)
    OR NOT EXISTS (SELECT 1 FROM linex.audit_events WHERE action='connection.create')
    OR (${github} AND NOT EXISTS (SELECT 1 FROM linex.github_connection_operations WHERE kind='authorize' AND state='succeeded'))
  THEN RAISE EXCEPTION 'credential confidentiality fixture was not exercised'; END IF;
  IF EXISTS (SELECT 1 FROM linex.codex_credential_versions)
    AND NOT EXISTS (SELECT 1 FROM linex.audit_events WHERE action='codex_credential.device_forbidden')
  THEN RAISE EXCEPTION 'revoked Codex device intent did not leave audit evidence'; END IF;
END
$fixture$;
`,
  );
}

function prepareHttpContractDatabase(runtimeUrl, migrationUrl, name) {
  const targetDatabase = database + '_' + name;
  psql(
    'postgres',
    [
      'CREATE DATABASE ' + targetDatabase + ';',
      'REVOKE ALL PRIVILEGES ON DATABASE ' + targetDatabase + ' FROM PUBLIC;',
      'GRANT CONNECT, CREATE ON DATABASE ' + targetDatabase + ' TO ' + migrationRole + ';',
      'GRANT CONNECT ON DATABASE ' + targetDatabase + ' TO ' + runtimeRole + ';',
    ].join('\n'),
  );
  psql(targetDatabase, 'REVOKE CREATE ON SCHEMA public FROM PUBLIC;\n');
  const forTarget = (original) => {
    const url = new URL(original);
    url.pathname = targetDatabase;
    return url.href;
  };
  const isolatedRuntime = forTarget(runtimeUrl);
  const isolatedMigration = forTarget(migrationUrl);
  run('make', ['--no-print-directory', 'migrate'], {
    env: {
      ...process.env,
      LINEX_ENVIRONMENT: 'production',
      LINEX_DATABASE_URL: isolatedRuntime,
      LINEX_DATABASE_MIGRATION_URL: isolatedMigration,
    },
    timeout: 120_000,
  });
  return {
    targetDatabase,
    testEnvironment: {
      ...process.env,
      LINEX_TEST_DATABASE_RUNTIME_URL: isolatedRuntime,
      LINEX_TEST_DATABASE_MIGRATION_URL: isolatedMigration,
    },
  };
}

function runKeyLifecycleVertical(runtimeUrl, migrationUrl) {
  console.log('Running the credential key lifecycle vertical contract.');
  // The legacy fixture scenarios deliberately revoke identities used in the HTTP tests.
  const { targetDatabase, testEnvironment } = prepareHttpContractDatabase(
    runtimeUrl,
    migrationUrl,
    'keys',
  );
  const result = run(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'linex-manager',
      '--test',
      'git_vertical',
      'key_lifecycle_vertical_contract',
      '--',
      '--exact',
      '--ignored',
      '--nocapture',
    ],
    {
      env: testEnvironment,
      timeout: 300_000,
    },
  );
  if (!result.includes('test result: ok. 1 passed;'))
    fail('credential key lifecycle vertical did not execute');
  assertPersistedCredentialConfidentiality(targetDatabase);
  console.log('Credential key lifecycle vertical and persisted confidentiality contracts passed.');
}

async function main() {
  const shard = process.env.POSTGRES_TEST_SHARD ?? 'all';
  if (
    ![
      'all',
      'verticals',
      'plane-vertical',
      'key-vertical',
      'ingestion',
      ...Object.keys(contractShards),
    ].includes(shard)
  )
    fail('invalid PostgreSQL integration shard');
  if (!image || !/@sha256:[0-9a-f]{64}$/.test(image)) {
    fail('the PostgreSQL integration image must be pinned by digest');
  }
  // Build separately so the liveness deadline measures startup only.
  console.log('Building Manager for the PostgreSQL contracts.');
  run('cargo', ['build', '--locked', '-p', 'linex-manager'], { timeout: 300_000 });
  console.log('Starting isolated PostgreSQL with TLS.');
  const certificates = generateCertificates();
  const envFile = join(temporary, 'postgres.env');
  writeFileSync(envFile, `POSTGRES_PASSWORD=${adminPassword}\nPGDATA=/var/lib/postgresql/data\n`);
  chmodSync(envFile, 0o600);

  run('docker', ['pull', image], { timeout: 180_000 });
  run('docker', ['network', 'create', network]);
  networkCreated = true;
  run('docker', [
    'run',
    '--detach',
    '--name',
    container,
    '--network',
    network,
    '--publish',
    '127.0.0.1::5432',
    '--env-file',
    envFile,
    image,
  ]);
  containerCreated = true;
  await waitForPostgres();
  // The official entrypoint briefly starts an initialization server. Wait for
  // that process to hand over to the final postmaster before changing config.
  await new Promise((resolve) => setTimeout(resolve, 1_000));
  await waitForPostgres();

  run('docker', [
    'cp',
    certificates.serverChain,
    `${container}:/var/lib/postgresql/data/server.crt`,
  ]);
  run('docker', ['cp', certificates.serverKey, `${container}:/var/lib/postgresql/data/server.key`]);
  run('docker', [
    'exec',
    '--user',
    '0',
    container,
    'chown',
    'postgres:postgres',
    '/var/lib/postgresql/data/server.crt',
    '/var/lib/postgresql/data/server.key',
  ]);
  run('docker', [
    'exec',
    '--user',
    '0',
    container,
    'chmod',
    '600',
    '/var/lib/postgresql/data/server.key',
  ]);
  psql('postgres', "ALTER SYSTEM SET ssl = 'on';\n");
  run('docker', ['restart', container]);
  await waitForPostgres();

  const port = publishedPostgresPort();

  psql(
    'postgres',
    `
CREATE ROLE linex_runtime NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;
CREATE ROLE ${migrationRole} LOGIN PASSWORD '${migrationPassword}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOINHERIT;
CREATE ROLE ${runtimeRole} LOGIN PASSWORD '${runtimePassword}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;
GRANT linex_runtime TO ${runtimeRole} WITH INHERIT TRUE, SET FALSE, ADMIN FALSE;
CREATE DATABASE ${database};
REVOKE ALL PRIVILEGES ON DATABASE ${database} FROM PUBLIC;
GRANT CONNECT, CREATE ON DATABASE ${database} TO ${migrationRole};
GRANT CONNECT ON DATABASE ${database} TO ${runtimeRole};
`,
  );
  psql(database, 'REVOKE CREATE ON SCHEMA public FROM PUBLIC;\n');

  const query = (rootCertificate) =>
    `sslmode=verify-full&sslrootcert=${encodeURIComponent(rootCertificate)}`;
  const runtimeUrl = `postgresql://${runtimeRole}:${runtimePassword}@localhost:${port}/${database}?${query(certificates.rootCertificate)}`;
  const migrationUrl = `postgresql://${migrationRole}:${migrationPassword}@localhost:${port}/${database}?${query(certificates.rootCertificate)}`;
  const runtimeBadCaUrl = `postgresql://${runtimeRole}:${runtimePassword}@localhost:${port}/${database}?${query(certificates.badRoot)}`;
  const migrationBadCaUrl = `postgresql://${migrationRole}:${migrationPassword}@localhost:${port}/${database}?${query(certificates.badRoot)}`;
  const runtimeBadHostUrl = `postgresql://${runtimeRole}:${runtimePassword}@127.0.0.1:${port}/${database}?${query(certificates.rootCertificate)}`;
  const migrationBadHostUrl = `postgresql://${migrationRole}:${migrationPassword}@127.0.0.1:${port}/${database}?${query(certificates.rootCertificate)}`;
  const migrationCommandEnvironment = {
    ...process.env,
    LINEX_ENVIRONMENT: 'production',
    LINEX_DATABASE_URL: runtimeUrl,
    LINEX_DATABASE_MIGRATION_URL: migrationUrl,
  };
  const contractEnvironment = () => {
    const fixturePort = String(publishedPostgresPort());
    const fixtureUrl = (previous) => {
      const url = new URL(previous);
      url.port = fixturePort;
      return url.href;
    };
    return {
      ...process.env,
      LINEX_TEST_DATABASE_RUNTIME_URL: fixtureUrl(runtimeUrl),
      LINEX_TEST_DATABASE_MIGRATION_URL: fixtureUrl(migrationUrl),
      LINEX_TEST_DATABASE_RUNTIME_BAD_CA_URL: fixtureUrl(runtimeBadCaUrl),
      LINEX_TEST_DATABASE_MIGRATION_BAD_CA_URL: fixtureUrl(migrationBadCaUrl),
      LINEX_TEST_DATABASE_RUNTIME_BAD_HOST_URL: fixtureUrl(runtimeBadHostUrl),
      LINEX_TEST_DATABASE_MIGRATION_BAD_HOST_URL: fixtureUrl(migrationBadHostUrl),
    };
  };

  if (process.argv.includes('--codex-execution')) {
    const result = run(
      'cargo',
      [
        'test',
        '--locked',
        '-p',
        'linex-persistence-postgres',
        'credential_use::postgres_m5_3',
        '--',
        '--ignored',
        '--test-threads=1',
      ],
      {
        env: {
          ...process.env,
          LINEX_TEST_DATABASE_RUNTIME_URL: runtimeUrl,
          LINEX_TEST_DATABASE_MIGRATION_URL: migrationUrl,
        },
        timeout: 300_000,
      },
    );
    assertNoCanary(result, 'Codex execution credential contract');
    if (!result.includes('test result: ok. 2 passed;'))
      fail('Codex execution credential contracts did not execute');
    console.log(result);
    return;
  }

  if (process.argv.includes('--key-lifecycle')) {
    const result = run(
      'cargo',
      [
        'test',
        '--locked',
        '-p',
        'linex-persistence-postgres',
        'tests::key_lifecycle_contract::postgres_m5_1_contract',
        '--',
        '--exact',
        '--ignored',
        '--nocapture',
      ],
      {
        env: {
          ...process.env,
          LINEX_TEST_DATABASE_RUNTIME_URL: runtimeUrl,
          LINEX_TEST_DATABASE_MIGRATION_URL: migrationUrl,
        },
        timeout: 300_000,
      },
    );
    if (!result.includes('test result: ok. 1 passed;'))
      fail('key lifecycle database contract did not execute');
    console.log(result);
    runKeyLifecycleVertical(runtimeUrl, migrationUrl);
    return;
  }

  if (process.argv.includes('--walking-skeleton')) {
    run('node', ['tooling/checks/rust-boundaries.mjs']);
    const exclusion = run('cargo', [
      'test',
      '--locked',
      '-p',
      'linex-manager',
      '--test',
      'config_contract',
      'production_rejects_walking_skeleton_provider_switches',
      '--',
      '--exact',
    ]);
    if (!exclusion.includes('test result: ok. 1 passed;'))
      fail('fake configuration exclusion did not execute');
    run('make', ['--no-print-directory', 'migrate'], { env: migrationCommandEnvironment });
    const output = run(
      'cargo',
      [
        'test',
        '--locked',
        '-p',
        'linex-manager',
        '--test',
        'git_vertical',
        'walking_skeleton_contract',
        '--',
        '--exact',
        '--ignored',
        '--nocapture',
      ],
      {
        env: {
          ...process.env,
          LINEX_TEST_DATABASE_RUNTIME_URL: runtimeUrl,
          LINEX_TEST_DATABASE_MIGRATION_URL: migrationUrl,
          LINEX_TEST_WALKING_WORKSPACE: join(temporary, 'walking-checkout'),
        },
        timeout: 420_000,
      },
    );
    if (!output.includes('test result: ok. 1 passed;')) fail('walking skeleton did not execute');
    console.log(output);
    return;
  }

  if (shard === 'key-vertical') {
    runKeyLifecycleVertical(runtimeUrl, migrationUrl);
    return;
  }

  if (shard !== 'all' && shard !== 'schema') {
    run('make', ['--no-print-directory', 'migrate'], { env: migrationCommandEnvironment });
    const testEnvironment = contractEnvironment();
    if (shard === 'verticals') runGitHubVertical(testEnvironment);
    else if (shard === 'plane-vertical') runPlaneVertical(testEnvironment);
    else {
      // The discovery database fixtures reset the schema after the HTTP fixture.
      if (shard === 'github-discovery') runGitHubDiscoveryVertical(testEnvironment);
      runPostgresContracts(shard, testEnvironment);
    }
    return;
  }

  // A normal service process proves liveness while an empty database is not ready,
  // and must leave both the schema and migration history absent.
  const managerPort = await freePort();
  const serveOutput = [];
  serving = spawn('cargo', ['run', '--quiet', '--locked', '-p', 'linex-manager', '--', 'serve'], {
    cwd: root,
    env: {
      ...process.env,
      LINEX_ENVIRONMENT: 'test',
      LINEX_BIND_ADDR: `127.0.0.1:${managerPort}`,
      LINEX_DATABASE_URL: runtimeUrl,
      LINEX_DATABASE_MAX_CONNECTIONS: '1',
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  serving.stdout.on('data', (chunk) => serveOutput.push(chunk.toString()));
  serving.stderr.on('data', (chunk) => serveOutput.push(chunk.toString()));
  await waitForHttp(managerPort, serving, serveOutput);
  const live = await fetch(`http://127.0.0.1:${managerPort}/health/live`);
  const ready = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (live.status !== 200 || ready.status !== 503) {
    fail('blank-database health contract did not return liveness 200/readiness 503');
  }
  const schemaBefore = psql(database, "SELECT to_regnamespace('linex') IS NOT NULL;\n");
  if (!schemaBefore.endsWith('f')) fail('manager serve modified the blank database');

  // Exercise the public Make target itself before the adapter's destructive test cases.
  const migrationOutput = run('make', ['--no-print-directory', 'migrate'], {
    env: migrationCommandEnvironment,
    timeout: 120_000,
  });
  assertNoCanary(migrationOutput, 'make migrate output');

  const readyAfterMigration = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (
    readyAfterMigration.status !== 200 ||
    (await readyAfterMigration.text()) !== '{"status":"ready"}'
  ) {
    fail('compatible database did not make the running Manager ready');
  }

  const currentHistory = psql(
    database,
    "SELECT version || ':' || encode(checksum, 'hex') FROM linex._sqlx_migrations ORDER BY version;\n",
  );
  const currentHistoryRows = currentHistory.split('\n').map((row) => row.split(':'));
  if (
    currentHistoryRows.length !== 29 ||
    currentHistoryRows.some(
      ([version, checksum], index) =>
        version !== String(index + 1) || !/^[0-9a-f]{96}$/u.test(checksum),
    )
  ) {
    fail('current migration history did not contain twenty-nine SHA-384 checksums');
  }
  const abandonedUpdates = abandoned83647b5Checksums
    .map(
      (checksum, index) =>
        `UPDATE linex._sqlx_migrations SET checksum = decode('${checksum}', 'hex') WHERE version = ${index + 1};`,
    )
    .join('\n');
  psql(
    database,
    `CREATE TABLE public.m32_saved_history AS SELECT * FROM linex._sqlx_migrations WHERE version > 8; DELETE FROM linex._sqlx_migrations WHERE version > 8; ${abandonedUpdates}\n`,
  );
  const abandonedHistory = psql(
    database,
    "SELECT version || ':' || encode(checksum, 'hex') FROM linex._sqlx_migrations ORDER BY version;\n",
  );
  const abandonedOutput = runExpectFailure('make', ['--no-print-directory', 'migrate'], {
    env: migrationCommandEnvironment,
  });
  for (const expected of [
    'abandoned_migration_history',
    'docs/development/local-stack.md',
    'make reset-local',
  ]) {
    if (!abandonedOutput.includes(expected)) {
      fail(`exact abandoned migration history did not emit ${expected}`);
    }
  }
  await assertReadiness(managerPort, 503, 'exact abandoned migration history');
  const rejectedHistory = psql(
    database,
    "SELECT version || ':' || encode(checksum, 'hex') FROM linex._sqlx_migrations ORDER BY version;\n",
  );
  if (rejectedHistory !== abandonedHistory) {
    fail('abandoned-history rejection changed migration history');
  }
  const currentUpdates = currentHistoryRows
    .map(
      ([version, checksum]) =>
        `UPDATE linex._sqlx_migrations SET checksum = decode('${checksum}', 'hex') WHERE version = ${version};`,
    )
    .join('\n');
  psql(
    database,
    `${currentUpdates}\nINSERT INTO linex._sqlx_migrations SELECT * FROM public.m32_saved_history; DROP TABLE public.m32_saved_history;\n`,
  );

  const checksum = currentHistoryRows[0][1];
  if (!/^[0-9a-f]{96}$/.test(checksum)) fail('migration checksum was not SHA-384');
  psql(
    database,
    "UPDATE linex._sqlx_migrations SET checksum = decode(repeat('00', 48), 'hex') WHERE version = 1;\n",
  );
  const corruptReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  const corruptBody = await corruptReady.text();
  assertNoCanary(corruptBody, 'readiness response');
  if (corruptReady.status !== 503 || corruptBody !== '{"status":"not_ready"}') {
    fail('incompatible schema did not return the exact public 503 response');
  }
  const corruptMigrationOutput = runExpectFailure('make', ['--no-print-directory', 'migrate'], {
    env: migrationCommandEnvironment,
  });
  if (!corruptMigrationOutput.includes('migration_failed')) {
    fail('corrupt migration history did not retain the generic migration failure');
  }
  for (const forbidden of ['abandoned_migration_history', 'make reset-local']) {
    if (corruptMigrationOutput.includes(forbidden)) {
      fail('corrupt migration history received abandoned-history reset advice');
    }
  }
  for (const forbidden of [
    runtimeRole,
    migrationRole,
    'localhost',
    'linex._sqlx_migrations',
    'SELECT',
  ]) {
    if (corruptBody.includes(forbidden)) fail('readiness response exposed database detail');
  }
  psql(
    database,
    `UPDATE linex._sqlx_migrations SET checksum = decode('${checksum}', 'hex') WHERE version = 1;\n`,
  );
  const restoredReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (restoredReady.status !== 200) fail('restored compatible history did not recover readiness');

  psql('postgres', `ALTER ROLE ${runtimeRole} BYPASSRLS;\n`);
  const bypassReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (bypassReady.status !== 503) fail('BYPASSRLS runtime identity did not fail readiness');
  psql('postgres', `ALTER ROLE ${runtimeRole} NOBYPASSRLS;\n`);

  psql(database, `GRANT CREATE ON SCHEMA linex TO ${runtimeRole};\n`);
  const excessiveGrantReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (excessiveGrantReady.status !== 503) fail('excessive runtime grant did not fail readiness');
  psql(database, `REVOKE CREATE ON SCHEMA linex FROM ${runtimeRole};\n`);

  psql(database, `ALTER TABLE linex.organizations OWNER TO ${runtimeRole};\n`);
  const runtimeOwnerReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (runtimeOwnerReady.status !== 503) fail('runtime object ownership did not fail readiness');
  psql(database, `ALTER TABLE linex.organizations OWNER TO ${migrationRole};\n`);

  const extraRole = `linex_migration_extra_${suffix}`;
  psql('postgres', `CREATE ROLE ${extraRole} NOLOGIN; GRANT ${extraRole} TO ${migrationRole};\n`);
  const rejectedMigrationOutput = runExpectFailure('make', ['--no-print-directory', 'migrate'], {
    env: migrationCommandEnvironment,
  });
  if (!rejectedMigrationOutput.includes('insecure_role')) {
    fail('unsafe migration role did not return its bounded failure category');
  }
  psql('postgres', `REVOKE ${extraRole} FROM ${migrationRole}; DROP ROLE ${extraRole};\n`);
  const roleRestoredReady = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (roleRestoredReady.status !== 200) fail('restored role contract did not recover readiness');

  // Neither privileged login may be reachable through an incoming SET ROLE path.
  const attackerRole = `linex_attacker_${suffix}`;
  psql(
    'postgres',
    `CREATE ROLE ${attackerRole} LOGIN PASSWORD '${attackerPassword}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;\n`,
  );
  psql(
    'postgres',
    `GRANT ${migrationRole} TO ${attackerRole} WITH INHERIT TRUE, SET TRUE, ADMIN FALSE;\n`,
  );
  const assumedMigrationRole = psqlAs(
    database,
    attackerRole,
    attackerPassword,
    `SET ROLE ${migrationRole}; SELECT current_user::text;\n`,
  );
  if (!assumedMigrationRole.endsWith(migrationRole)) {
    fail('synthetic attacker did not establish the migration SET ROLE precondition');
  }
  await assertReadiness(managerPort, 503, 'incoming migration SET ROLE path');
  const incomingMigrationOutput = runExpectFailure('make', ['--no-print-directory', 'migrate'], {
    env: {
      ...process.env,
      LINEX_ENVIRONMENT: 'production',
      LINEX_DATABASE_URL: runtimeUrl,
      LINEX_DATABASE_MIGRATION_URL: migrationUrl,
    },
  });
  if (!incomingMigrationOutput.includes('insecure_role')) {
    fail('incoming migration SET ROLE path did not return its bounded failure category');
  }
  psql('postgres', `REVOKE ${migrationRole} FROM ${attackerRole};\n`);
  await assertReadiness(managerPort, 200, 'removed migration SET ROLE path');

  psql(
    'postgres',
    `GRANT ${runtimeRole} TO ${attackerRole} WITH INHERIT TRUE, SET TRUE, ADMIN FALSE;\n`,
  );
  const assumedRuntimeRole = psqlAs(
    database,
    attackerRole,
    attackerPassword,
    `SET ROLE ${runtimeRole}; SELECT current_user::text;\n`,
  );
  if (!assumedRuntimeRole.endsWith(runtimeRole)) {
    fail('synthetic attacker did not establish the runtime SET ROLE precondition');
  }
  await assertReadiness(managerPort, 503, 'incoming runtime SET ROLE path');
  psql('postgres', `REVOKE ${runtimeRole} FROM ${attackerRole};\n`);
  await assertReadiness(managerPort, 200, 'removed runtime SET ROLE path');

  psql('postgres', `GRANT CONNECT ON DATABASE ${database} TO ${attackerRole};\n`);
  await assertReadiness(managerPort, 503, 'unexpected database grantee');
  psql(
    'postgres',
    `REVOKE CONNECT ON DATABASE ${database} FROM ${attackerRole}; DROP ROLE ${attackerRole};\n`,
  );
  await assertReadiness(managerPort, 200, 'removed unexpected database grantee');

  // Runtime readiness must validate the inferred migration owner, not merely
  // prove that it differs from the runtime login.
  psql('postgres', `ALTER ROLE ${migrationRole} BYPASSRLS;\n`);
  await assertReadiness(managerPort, 503, 'BYPASSRLS migration owner');
  psql('postgres', `ALTER ROLE ${migrationRole} NOBYPASSRLS;\n`);
  await assertReadiness(managerPort, 200, 'restored migration-owner attributes');

  setLinexOwner('postgres');
  await assertReadiness(managerPort, 503, 'superuser-owned Linex schema');
  setLinexOwner(migrationRole);
  await assertReadiness(managerPort, 200, 'restored migration ownership');

  // Readiness compares complete canonical policy expressions, so weakening an
  // existing allowlisted policy in place cannot retain a healthy schema.
  const policyReadId = '01991e31-6b31-7000-8000-000000000091';
  const policyWriteId = '01991e31-6b31-7000-8000-000000000092';
  const policyActorId = '01991e31-6b31-7000-8000-000000000090';
  psql(
    database,
    `INSERT INTO linex.users(id, created_at, lifecycle_state, revision, updated_at)
VALUES ('${policyActorId}', now(), 'active', 1, now());
INSERT INTO linex.organizations(id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation)
VALUES ('${policyReadId}', now(), 'Policy read', 'active', 1, now(), '${policyActorId}', 1);
ALTER POLICY organizations_context_policy ON linex.organizations USING (true) WITH CHECK (true);\n`,
  );
  const alteredPolicyExposure = psqlAs(
    database,
    runtimeRole,
    runtimePassword,
    `SELECT id FROM linex.organizations WHERE id = '${policyReadId}';\n`,
  );
  if (!alteredPolicyExposure.includes(policyReadId)) {
    fail('altered RLS expression did not establish the runtime read precondition');
  }
  await assertReadiness(managerPort, 503, 'altered allowlisted RLS policy expression');
  psql(
    database,
    `ALTER POLICY organizations_context_policy ON linex.organizations
USING (
  linex.context_is_valid()
  AND CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'user_self' THEN
      linex.context_user_is_active()
      AND linex.current_user_is_member(id)
    WHEN 'tenant' THEN
      id = linex.context_organization_id()
      AND lifecycle_state = 'active'
      AND (
        pg_catalog.current_setting('linex.system_actor', true) = 'manager'
        OR (
          linex.context_user_is_active()
          AND linex.current_user_is_member(id)
        )
      )
    WHEN 'platform_organization' THEN id = linex.context_organization_id()
    WHEN 'platform_global' THEN true
    ELSE false
  END
)
WITH CHECK (
  linex.context_is_valid()
  AND CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'tenant' THEN
      id = linex.context_organization_id()
      AND lifecycle_state = 'active'
      AND (
        pg_catalog.current_setting('linex.system_actor', true) = 'manager'
        OR linex.current_user_is_member(id)
      )
    WHEN 'platform_organization' THEN id = linex.context_organization_id()
    WHEN 'platform_global' THEN true
    ELSE false
  END
);\n`,
  );
  await assertReadiness(managerPort, 200, 'restored canonical RLS policy expression');

  // RLS-helper definitions are canonical readiness input, not merely a list of
  // names and attributes. A same-signature body replacement must fail closed.
  const contextBootstrapDefinition = psql(
    database,
    "SELECT pg_catalog.pg_get_functiondef('linex.context_bootstrap_operation()'::regprocedure);\n",
  );
  psql(
    database,
    `CREATE OR REPLACE FUNCTION linex.context_bootstrap_operation()
RETURNS text LANGUAGE sql STABLE SECURITY INVOKER SET search_path = pg_catalog
RETURN 'weakened';\n`,
  );
  await assertReadiness(managerPort, 503, 'same-signature RLS-helper body replacement');
  psql(database, `${contextBootstrapDefinition}\n`);
  await assertReadiness(managerPort, 200, 'restored canonical RLS-helper body');

  // The complete RLS policy set is also allowlisted. An extra permissive policy
  // is demonstrated to expose both reads and writes through the runtime role.
  psql(
    database,
    'CREATE POLICY review_backdoor ON linex.organizations AS PERMISSIVE FOR ALL TO linex_runtime USING (true) WITH CHECK (true);\n',
  );
  const exposedOrganizations = psqlAs(
    database,
    runtimeRole,
    runtimePassword,
    `SELECT id FROM linex.organizations WHERE id = '${policyReadId}';
INSERT INTO linex.organizations(id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation)
VALUES ('${policyWriteId}', now(), 'Policy write', 'active', 1, now(), '${policyActorId}', 1) RETURNING id;\n`,
  );
  if (
    !exposedOrganizations.includes(policyReadId) ||
    !exposedOrganizations.includes(policyWriteId)
  ) {
    fail('extra permissive policy did not establish the runtime read/write precondition');
  }
  await assertReadiness(managerPort, 503, 'additional permissive RLS policy');
  psql(
    database,
    `DROP POLICY review_backdoor ON linex.organizations;
DELETE FROM linex.organizations WHERE id IN ('${policyReadId}', '${policyWriteId}');\n`,
  );
  await assertReadiness(managerPort, 200, 'restored exact RLS policy set');

  // Column ACLs and unexpected relation kinds must not provide a route to
  // global data that table-level privilege checks overlook.
  const globalUserId = '01991e31-6b31-7000-8000-000000000093';
  psql(
    database,
    `INSERT INTO linex.users(id, created_at, lifecycle_state, revision, updated_at)
VALUES ('${globalUserId}', now(), 'active', 1, now());
GRANT SELECT(id) ON linex.users TO linex_runtime;\n`,
  );
  const exposedColumn = psqlAs(
    database,
    runtimeRole,
    runtimePassword,
    `SELECT id FROM linex.users WHERE id = '${globalUserId}';\n`,
  );
  if (exposedColumn !== '') {
    fail('forced user RLS did not contain an unexpected column grant');
  }
  await assertReadiness(managerPort, 503, 'runtime column grant');
  psql(database, 'REVOKE SELECT(id) ON linex.users FROM linex_runtime;\n');
  await assertReadiness(managerPort, 200, 'removed runtime column grant');

  psql(
    database,
    `CREATE VIEW linex.review_user_ids AS SELECT id FROM linex.users;
ALTER VIEW linex.review_user_ids OWNER TO ${migrationRole};
GRANT SELECT ON linex.review_user_ids TO linex_runtime;\n`,
  );
  const exposedView = psqlAs(
    database,
    runtimeRole,
    runtimePassword,
    `SELECT id FROM linex.review_user_ids WHERE id = '${globalUserId}';\n`,
  );
  if (exposedView !== '') {
    fail('forced user RLS did not contain an unexpected view grant');
  }
  await assertReadiness(managerPort, 503, 'unexpected runtime-readable view');
  psql(database, 'DROP VIEW linex.review_user_ids;\n');
  await assertReadiness(managerPort, 200, 'removed unexpected view');
  psql(database, `DELETE FROM linex.users WHERE id = '${globalUserId}';\n`);

  // Effective runtime DDL authority is denied across every non-temporary schema.
  psql(database, `GRANT CREATE ON SCHEMA public TO ${runtimeRole};\n`);
  const runtimeDdl = psqlAs(
    database,
    runtimeRole,
    runtimePassword,
    'CREATE TABLE public.review_runtime_ddl(value integer); DROP TABLE public.review_runtime_ddl;\n',
  );
  if (!runtimeDdl.includes('CREATE TABLE') || !runtimeDdl.includes('DROP TABLE')) {
    fail('public schema grant did not establish the runtime DDL precondition');
  }
  await assertReadiness(managerPort, 503, 'runtime public-schema CREATE');
  psql(database, `REVOKE CREATE ON SCHEMA public FROM ${runtimeRole};\n`);
  await assertReadiness(managerPort, 200, 'removed runtime public-schema CREATE');

  // Constraint definitions, not only their names, are part of compatibility.
  const uuidV4 = '550e8400-e29b-41d4-a716-446655440000';
  psql(
    database,
    `ALTER TABLE linex.organizations DROP CONSTRAINT organizations_id_uuid_v7;
ALTER TABLE linex.organizations ADD CONSTRAINT organizations_id_uuid_v7 CHECK (true);
INSERT INTO linex.organizations(id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation)
VALUES ('${uuidV4}', now(), 'UUID check', 'active', 1, now(), '${policyActorId}', 1);\n`,
  );
  await assertReadiness(managerPort, 503, 'weakened same-name UUIDv7 constraint');
  psql(
    database,
    `DELETE FROM linex.organizations WHERE id = '${uuidV4}';
ALTER TABLE linex.organizations DROP CONSTRAINT organizations_id_uuid_v7;
ALTER TABLE linex.organizations ADD CONSTRAINT organizations_id_uuid_v7 CHECK (
  pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
);\n`,
  );
  await assertReadiness(managerPort, 200, 'restored UUIDv7 constraint definition');
  psql(database, `DELETE FROM linex.users WHERE id = '${policyActorId}';\n`);

  // Representative-scale plans must select the indexes that make the
  // Rust-owned bounded operations viable. The planner is not forced away from
  // sequential scans; these are real PostgreSQL 18 choices after ANALYZE.
  const planActorId = '01991e31-6b31-7000-8000-000000001001';
  const planMemberUserId = '01991e31-6b31-7000-8000-000000001002';
  const planOrganizationId = '01991e31-6b31-7000-8000-000000002001';
  const planMembershipId = '01991e31-6b31-7000-8000-000000003001';
  const planProjectId = '01991e31-6b31-7000-8000-000000004001';
  psqlPlanFixture(
    database,
    `CREATE TEMP TABLE plan_users AS
SELECT n, uuidv7() AS id FROM generate_series(1, 12000) AS generated(n);
INSERT INTO linex.users(id, created_at, lifecycle_state, revision, updated_at)
VALUES
  ('${planActorId}', now(), 'active', 1, now()),
  ('${planMemberUserId}', now(), 'active', 1, now());
INSERT INTO linex.users(id, created_at, lifecycle_state, revision, updated_at)
SELECT id, now(), 'active', 1, now() FROM plan_users;
INSERT INTO linex.github_identities(
  user_id, github_user_id, login, display_name, verified_email_status,
  created_at, profile_refreshed_at, email_snapshot_refreshed_at
) VALUES
  ('${planActorId}', 800001, 'plan-actor', 'Plan actor', 'available', now(), now(), now()),
  ('${planMemberUserId}', 800002, 'plan-member', 'Plan member', 'available', now(), now(), now());
INSERT INTO linex.github_identities(
  user_id, github_user_id, login, display_name, verified_email_status,
  created_at, profile_refreshed_at, email_snapshot_refreshed_at
)
SELECT id, 900000 + n, 'plan-user-' || n, 'Plan user ' || n, 'available', now(), now(), now()
FROM plan_users;
INSERT INTO linex.github_verified_emails(
  user_id, original_email, normalized_email, is_primary, snapshot_refreshed_at
) VALUES
  ('${planActorId}', 'plan-actor@example.invalid', 'plan-actor@example.invalid', true, now()),
  ('${planMemberUserId}', 'plan-target@example.invalid', 'plan-target@example.invalid', true, now());
INSERT INTO linex.github_verified_emails(
  user_id, original_email, normalized_email, is_primary, snapshot_refreshed_at
)
SELECT id, 'plan-' || n || '@example.invalid', 'plan-' || n || '@example.invalid', true, now()
FROM plan_users;
INSERT INTO linex.organizations(
  id, created_at, display_name, lifecycle_state, revision, updated_at,
  created_by_user_id, authorization_generation
) VALUES ('${planOrganizationId}', now(), 'Plan organization', 'active', 1, now(), '${planActorId}', 1);
INSERT INTO linex.organizations(
  id, created_at, display_name, lifecycle_state, revision, updated_at,
  created_by_user_id, authorization_generation
)
SELECT uuidv7(), now(), 'Plan organization ' || n, 'active', 1, now(), '${planActorId}', 1
FROM generate_series(1, 12000) AS generated(n);
INSERT INTO linex.organization_memberships(
  id, organization_id, user_id, role, revision, created_at, updated_at
) VALUES
  (uuidv7(), '${planOrganizationId}', '${planActorId}', 'owner', 1, now(), now()),
  ('${planMembershipId}', '${planOrganizationId}', '${planMemberUserId}', 'member', 1, now(), now());
CREATE TEMP TABLE plan_memberships AS
SELECT plan_users.n, uuidv7() AS id, plan_users.id AS user_id FROM plan_users;
INSERT INTO linex.organization_memberships(
  id, organization_id, user_id, role, revision, created_at, updated_at
)
SELECT id, '${planOrganizationId}', user_id, 'member', 1, now(), now()
FROM plan_memberships;
INSERT INTO linex.projects(id, organization_id, created_by_user_id, created_at, display_name, lifecycle_state, revision, updated_at, grant_generation)
VALUES ('${planProjectId}', '${planOrganizationId}', '${planActorId}', now(), 'Plan fixture', 'draft', 1, now(), 1);
INSERT INTO linex.project_role_assignments(
  id, organization_id, project_id, organization_membership_id,
  membership_role, role, revision, created_at, updated_at
) VALUES (
  uuidv7(), '${planOrganizationId}', '${planProjectId}', '${planMembershipId}',
  'member', 'viewer', 1, now(), now()
);
INSERT INTO linex.project_role_assignments(
  id, organization_id, project_id, organization_membership_id,
  membership_role, role, revision, created_at, updated_at
)
SELECT uuidv7(), '${planOrganizationId}', '${planProjectId}', id,
  'member', 'viewer', 1, now(), now()
FROM plan_memberships;
INSERT INTO linex.sessions(
  id, user_id, verifier_hash, created_at, last_seen_at,
  inactivity_expires_at, absolute_expires_at,
  inactivity_timeout_seconds, csrf_token
)
SELECT uuidv7(), id, decode(lpad(to_hex(n), 64, '0'), 'hex'),
  now() - interval '10 days', now() - interval '1 day',
  CASE WHEN n % 2 = 0 THEN now() - interval '1 hour' ELSE now() + interval '1 day' END,
  now() + interval '10 days', 604800,
  decode(lpad(to_hex(n + 20000), 64, '0'), 'hex')
FROM plan_users;
INSERT INTO linex.platform_idempotency_records(
  id, actor_user_id, operation, key_hash, request_fingerprint,
  response_status, response_body, created_at, expires_at
)
SELECT uuidv7(), '${planActorId}', 'organization.create',
  decode(lpad(to_hex(n), 64, '0'), 'hex'),
  decode(lpad(to_hex(n + 20000), 64, '0'), 'hex'),
  201, '{}'::jsonb, now() - interval '23 hours',
  CASE WHEN n % 2 = 0 THEN now() - interval '1 hour' ELSE now() + interval '1 hour' END
FROM generate_series(1, 12000) AS generated(n);
INSERT INTO linex.organization_idempotency_records(
  id, organization_id, actor_user_id, operation, key_hash, request_fingerprint,
  response_status, response_body, created_at, expires_at
)
SELECT uuidv7(), '${planOrganizationId}', '${planActorId}', 'membership.add',
  decode(lpad(to_hex(n), 64, '0'), 'hex'),
  decode(lpad(to_hex(n + 20000), 64, '0'), 'hex'),
  201, '{}'::jsonb, now() - interval '23 hours',
  CASE WHEN n % 2 = 0 THEN now() - interval '1 hour' ELSE now() + interval '1 hour' END
FROM generate_series(1, 12000) AS generated(n);
ANALYZE linex.users;
ANALYZE linex.organizations;
ANALYZE linex.github_identities;
ANALYZE linex.github_verified_emails;
ANALYZE linex.sessions;
ANALYZE linex.organization_memberships;
ANALYZE linex.platform_idempotency_records;
ANALYZE linex.organization_idempotency_records;
ANALYZE linex.projects;
ANALYZE linex.project_role_assignments;
`,
  );
  assertIndexPlan(
    'bounded session cleanup',
    `SELECT id, revoked_at IS NOT NULL, revocation_reason,
       inactivity_expires_at <= transaction_timestamp(),
       absolute_expires_at <= transaction_timestamp()
     FROM linex.sessions
     WHERE 1000::integer BETWEEN 1 AND 1000
       AND (revoked_at IS NOT NULL
         OR inactivity_expires_at <= transaction_timestamp()
         OR absolute_expires_at <= transaction_timestamp())
     ORDER BY LEAST(inactivity_expires_at, absolute_expires_at), id
     LIMIT 1000 FOR UPDATE SKIP LOCKED`,
    ['sessions_cleanup', 'Limit', 'LockRows'],
  );
  assertIndexPlan(
    'bounded platform idempotency cleanup',
    `WITH expired AS (
       SELECT id FROM linex.platform_idempotency_records
       WHERE 1000::integer BETWEEN 1 AND 1000
         AND expires_at <= transaction_timestamp()
       ORDER BY expires_at, id LIMIT 1000 FOR UPDATE SKIP LOCKED
     )
     DELETE FROM linex.platform_idempotency_records AS record
     USING expired WHERE record.id = expired.id`,
    ['platform_idempotency_expiry', 'Limit', 'LockRows'],
  );
  assertIndexPlan(
    'bounded organization idempotency cleanup',
    `WITH expired AS (
       SELECT id FROM linex.organization_idempotency_records
       WHERE 1000::integer BETWEEN 1 AND 1000
         AND expires_at <= transaction_timestamp()
       ORDER BY expires_at, id LIMIT 1000 FOR UPDATE SKIP LOCKED
     )
     DELETE FROM linex.organization_idempotency_records AS record
     USING expired WHERE record.id = expired.id`,
    ['organization_idempotency_expiry', 'Limit', 'LockRows'],
  );
  assertIndexPlan(
    'exact platform idempotency replacement',
    `DELETE FROM linex.platform_idempotency_records
     WHERE actor_user_id = '${planActorId}'
       AND operation = 'organization.create'
       AND key_hash = decode(lpad(to_hex(1), 64, '0'), 'hex')
       AND expires_at <= transaction_timestamp()`,
    ['platform_idempotency_scope_unique'],
  );
  assertIndexPlan(
    'exact organization idempotency replacement',
    `DELETE FROM linex.organization_idempotency_records
     WHERE organization_id = '${planOrganizationId}'
       AND actor_user_id = '${planActorId}'
       AND operation = 'membership.add'
       AND key_hash = decode(lpad(to_hex(1), 64, '0'), 'hex')
       AND expires_at <= transaction_timestamp()`,
    ['organization_idempotency_scope_unique'],
  );
  assertIndexPlan(
    'normalized verified-email admission lookup',
    `SELECT account.id, account.lifecycle_state, identity.login, identity.display_name
     FROM linex.github_verified_emails email
     JOIN linex.users account ON account.id = email.user_id
     JOIN linex.github_identities identity ON identity.user_id = account.id
     WHERE email.normalized_email = 'plan-target@example.invalid'
     ORDER BY account.id LIMIT 2`,
    ['github_verified_emails_normalized_email', 'users_pkey', 'github_identities_pkey'],
    ['Seq Scan on github_verified_emails'],
  );
  assertIndexPlan(
    'user serialization lock',
    `SELECT lifecycle_state FROM linex.users WHERE id = '${planActorId}' FOR UPDATE`,
    ['users_pkey', 'LockRows'],
  );
  assertIndexPlan(
    'organization serialization lock',
    `SELECT revision FROM linex.organizations WHERE id = '${planOrganizationId}' FOR UPDATE`,
    ['organizations_pkey', 'LockRows'],
  );
  assertIndexPlan(
    'final-owner count',
    `SELECT count(*) FROM linex.organization_memberships
     WHERE organization_id = '${planOrganizationId}' AND role = 'owner'`,
    ['organization_memberships_owners'],
  );
  assertIndexPlan(
    'ordered project-role cleanup',
    `SELECT id, project_id, role, revision FROM linex.project_role_assignments
     WHERE organization_id = '${planOrganizationId}'
       AND organization_membership_id = '${planMembershipId}'
     ORDER BY project_id, id FOR UPDATE`,
    ['project_role_assignments_membership_cleanup', 'LockRows'],
    ['Sort'],
  );
  assertIndexPlan(
    'organization membership lookup',
    `SELECT id, role, revision FROM linex.organization_memberships
     WHERE organization_id = '${planOrganizationId}' AND user_id = '${planMemberUserId}'`,
    ['organization_memberships_user_page'],
  );
  assertIndexPlan(
    'current-user project access',
    `SELECT 1 FROM linex.organization_memberships membership
     LEFT JOIN linex.project_role_assignments assignment
       ON assignment.organization_id = membership.organization_id
      AND assignment.organization_membership_id = membership.id
      AND assignment.project_id = '${planProjectId}'
     WHERE membership.organization_id = '${planOrganizationId}'
       AND membership.user_id = '${planMemberUserId}'
       AND (membership.role = 'owner' OR assignment.id IS NOT NULL)`,
    ['organization_memberships_user_page', 'project_role_assignments_membership_cleanup'],
  );

  // Close the readiness process before the Rust fixtures reset the shared
  // disposable database. Otherwise its real cleanup runner can claim jobs
  // that a contract intentionally leaves pending for a specific replica.
  run('docker', ['stop', container], { timeout: 30_000 });
  const liveWithoutDatabase = await fetch(`http://127.0.0.1:${managerPort}/health/live`);
  const readyWithoutDatabase = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (liveWithoutDatabase.status !== 200 || readyWithoutDatabase.status !== 503) {
    fail('database loss did not preserve liveness 200 and readiness 503');
  }
  assertNoCanary(await readyWithoutDatabase.text(), 'unavailable readiness response');
  await stopServe();
  if (serving.exitCode !== 0) failWithServeOutput('Manager did not shut down cleanly', serveOutput);
  assertNoCanary(serveOutput.join(''), 'Manager serve output');
  run('docker', ['start', container]);
  await waitForPostgres();
  const testEnvironment = contractEnvironment();
  runPostgresContracts(shard, testEnvironment);
  if (shard === 'all') {
    const {
      LINEX_TEST_DATABASE_RUNTIME_URL: runtime,
      LINEX_TEST_DATABASE_MIGRATION_URL: migration,
    } = testEnvironment;
    // The discovery and GitHub connection fixtures use the same actor and session identities.
    runGitHubDiscoveryVertical(
      prepareHttpContractDatabase(runtime, migration, 'discovery').testEnvironment,
    );
    runPlaneVertical(testEnvironment);
    runGitHubVertical(testEnvironment);
    runKeyLifecycleVertical(runtime, migration);
  }
}

function runPostgresContracts(shard, testEnvironment) {
  const inventory = run(
    'cargo',
    ['test', '-p', 'linex-persistence-postgres', 'postgres_m', '--', '--list', '--ignored'],
    { env: testEnvironment, timeout: 120_000 },
  );
  const cases = [
    ...inventory.matchAll(/^(\S+::postgres_m(\d[\d_]*(?:_[a-z][a-z0-9_]*)?)_contract): test$/gmu),
  ];
  const assignedContracts = Object.values(contractShards).flat().sort();
  const discoveredContracts = cases.map(([, , contract]) => contract).sort();
  if (
    new Set(assignedContracts).size !== assignedContracts.length ||
    assignedContracts.join(',') !== discoveredContracts.join(',')
  ) {
    fail(
      `PostgreSQL shard inventory drifted: assigned ${assignedContracts.join(', ')}; discovered ${discoveredContracts.join(', ')}`,
    );
  }
  const selectedContracts =
    shard === 'ingestion'
      ? [...contractShards['ingestion-delivery'], ...contractShards['ingestion-lifecycle']]
      : contractShards[shard];
  const selectedCases =
    shard === 'all'
      ? cases
      : cases.filter(([, , contract]) => selectedContracts.includes(contract));
  console.log(`Running ${selectedCases.length} PostgreSQL database contracts (${shard}).`);

  const requiresTaskHttp = (milestone) => ['3_6_refresh', '4_5', '4_6'].includes(milestone);
  const extendedDeadline = ['3_6_ingestion_delivery', '3_6_ingestion_lifecycle', '3_6_refresh'];
  const taskHttpContract = selectedCases.some(([, , milestone]) => requiresTaskHttp(milestone))
    ? buildTaskHttpContract()
    : undefined;

  // Keep the fixtures sequential on each disposable database.
  for (const [, name, milestone] of selectedCases) {
    console.log(`Running PostgreSQL contract ${name}.`);
    const browserRefresh = milestone === '3_6_refresh';
    const output = run(
      'cargo',
      [
        'test',
        '-p',
        'linex-persistence-postgres',
        name,
        '--',
        '--exact',
        '--ignored',
        '--nocapture',
      ],
      {
        env: requiresTaskHttp(milestone)
          ? { ...testEnvironment, LINEX_TEST_TASK_HTTP_CONTRACT: taskHttpContract }
          : testEnvironment,
        timeout: extendedDeadline.includes(milestone) ? 420_000 : 300_000,
      },
    );
    if (!output.includes('test result: ok. 1 passed;'))
      fail(`PostgreSQL contract ${name} did not execute`);
    if (
      browserRefresh &&
      output.match(/M4\.6 browser Plane refresh HTTP contract passed/g)?.length !== 3
    )
      fail('M4.6 browser Plane refresh HTTP scenarios did not all execute');
    if (milestone === '4_5' && !output.includes('M4.6 completion-health HTTP contract passed'))
      fail('M4.6 completion-health HTTP contract did not execute');
    if (
      milestone === '4_6' &&
      (!output.includes('M4.6 task-command HTTP contract passed') ||
        !output.includes('M4.6 GitHub removal HTTP contract passed'))
    )
      fail('M4.6 task-command HTTP contract did not execute');
    console.log(`PostgreSQL contract ${name} passed.`);
  }
  console.log(`PostgreSQL database contracts (${shard}) passed.`);
}

function buildTaskHttpContract() {
  const managerArtifacts = run('cargo', [
    'test',
    '-p',
    'linex-manager',
    '--test',
    'git_vertical',
    '--no-run',
    '--message-format=json',
  ]);
  const taskHttpContract = managerArtifacts
    .split('\n')
    .map((line) => JSON.parse(line))
    .find(
      (entry) =>
        entry.reason === 'compiler-artifact' &&
        entry.target.name === 'git_vertical' &&
        entry.executable,
    )?.executable;
  if (!taskHttpContract) fail('Manager task HTTP contract binary missing');
  return taskHttpContract;
}

function runPlaneVertical(testEnvironment) {
  console.log('Running the Plane HTTP vertical contract.');
  const planeVertical = run(
    'cargo',
    ['test', '-p', 'linex-manager', '--test', 'plane_vertical', '--', '--ignored', '--nocapture'],
    { env: testEnvironment, timeout: 120_000 },
  );
  if (!planeVertical.includes('1 passed'))
    fail('Plane HTTP/application/PostgreSQL vertical contract did not execute');
  assertPersistedCredentialConfidentiality(database, { github: false });
  console.log('Plane HTTP vertical and persisted confidentiality contracts passed.');
}

function runGitHubDiscoveryVertical(testEnvironment) {
  console.log('Running the GitHub installation discovery HTTP contract.');
  const result = run(
    buildTaskHttpContract(),
    ['github_installation_discovery_http_contract', '--exact', '--ignored', '--nocapture'],
    { env: testEnvironment, timeout: 90_000 },
  );
  if (!result.includes('test result: ok. 1 passed;'))
    fail('GitHub installation discovery HTTP contract did not execute');
  console.log('GitHub installation discovery HTTP contract passed.');
}

function runGitHubVertical(testEnvironment) {
  console.log('Running the GitHub HTTP vertical contract.');
  const gitVertical = run(
    'cargo',
    [
      'test',
      '-p',
      'linex-manager',
      '--test',
      'git_vertical',
      'git_connection_vertical_contract',
      '--',
      '--exact',
      '--ignored',
      '--nocapture',
    ],
    // This fixture also exercises Plane ingestion through the same HTTP and database paths.
    { env: testEnvironment, timeout: 420_000 },
  );
  if (!gitVertical.includes('1 passed'))
    fail('GitHub HTTP/session/application/PostgreSQL vertical contract did not execute');
  assertPersistedCredentialConfidentiality(database);

  for (const generated of [
    'openapi/manager-v1.json',
    'manager-ui/src/lib/api/generated/client.gen.ts',
    'manager-ui/src/lib/api/generated/types.gen.ts',
  ]) {
    assertNoCanary(readFileSync(join(root, generated), 'utf8'), generated);
  }

  console.log('GitHub HTTP vertical and persisted confidentiality contracts passed.');
}

try {
  await main();
} finally {
  await stopServe();
  cleanup();
}
