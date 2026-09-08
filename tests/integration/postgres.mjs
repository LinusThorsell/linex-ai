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

function run(program, args, options = {}) {
  const result = spawnSync(program, args, {
    cwd: root,
    encoding: 'utf8',
    input: options.input,
    env: options.env ?? process.env,
    timeout: options.timeout ?? 120_000,
    maxBuffer: 16 * 1024 * 1024,
  });
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  assertNoCanary(output, `${program} ${args[0] ?? ''}`);
  if (result.error || result.status !== 0) {
    const detail = options.sensitive ? '' : `: ${cleanOutput(output).trim().slice(-4000)}`;
    fail(`${program} ${args[0] ?? ''} failed${detail}`);
  }
  return result.stdout.trim();
}

function runExpectFailure(program, args, options = {}) {
  const result = spawnSync(program, args, {
    cwd: root,
    encoding: 'utf8',
    env: options.env ?? process.env,
    timeout: options.timeout ?? 120_000,
    maxBuffer: 16 * 1024 * 1024,
  });
  const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
  assertNoCanary(output, `${program} ${args[0] ?? ''} failure`);
  if (result.error || result.status === 0) {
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
ALTER FUNCTION linex.purge_expired_sessions(integer) OWNER TO ${owner};
ALTER FUNCTION linex.lock_session_user(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.purge_expired_platform_idempotency(integer) OWNER TO ${owner};
ALTER FUNCTION linex.purge_expired_organization_idempotency(integer) OWNER TO ${owner};
ALTER FUNCTION linex.delete_expired_platform_idempotency(uuid, bytea) OWNER TO ${owner};
ALTER FUNCTION linex.delete_expired_organization_idempotency(uuid, uuid, bytea) OWNER TO ${owner};
ALTER FUNCTION linex.enforce_assignable_project_membership() OWNER TO ${owner};
ALTER FUNCTION linex.enforce_owner_has_no_project_assignments() OWNER TO ${owner};
ALTER FUNCTION linex.delete_expired_project_role_idempotency(uuid, uuid, text, bytea) OWNER TO ${owner};
ALTER FUNCTION linex.context_bootstrap_operation() OWNER TO ${owner};
ALTER FUNCTION linex.current_user_is_owner(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.current_user_has_project_access(uuid, uuid) OWNER TO ${owner};
ALTER FUNCTION linex.context_user_is_active() OWNER TO ${owner};
ALTER FUNCTION linex.context_can_access_user(uuid) OWNER TO ${owner};
ALTER FUNCTION linex.eligible_user_by_verified_email(text) OWNER TO ${owner};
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
    const result = spawnSync('docker', ['exec', container, 'pg_isready', '-U', 'postgres'], {
      cwd: root,
      encoding: 'utf8',
    });
    if (result.status === 0) return;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  fail('PostgreSQL did not become ready within 60 seconds');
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
      const live = await fetch(`http://127.0.0.1:${port}/health/live`);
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
    const result = spawnSync('docker', ['rm', '--force', container], {
      cwd: root,
      stdio: 'ignore',
    });
    if (result.error || result.status !== 0) failures.push(`container ${container}`);
    containerCreated = false;
  }
  if (networkCreated) {
    const result = spawnSync('docker', ['network', 'rm', network], {
      cwd: root,
      stdio: 'ignore',
    });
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

async function main() {
  if (!image || !/@sha256:[0-9a-f]{64}$/.test(image)) {
    fail('the PostgreSQL integration image must be pinned by digest');
  }
  // A cold CI job has fetched Cargo sources but has not compiled the Manager.
  // Keep compilation outside the service-start deadline so that the liveness
  // contract measures process startup rather than runner build performance.
  run('cargo', ['build', '--locked', '-p', 'linex-manager'], { timeout: 300_000 });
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

  const portText = run('docker', ['port', container, '5432/tcp']);
  const port = Number(portText.slice(portText.lastIndexOf(':') + 1));
  if (!Number.isInteger(port) || port <= 0) fail('Docker did not publish a PostgreSQL port');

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
    env: {
      ...process.env,
      LINEX_ENVIRONMENT: 'production',
      LINEX_DATABASE_URL: runtimeUrl,
      LINEX_DATABASE_MIGRATION_URL: migrationUrl,
    },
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

  const checksum = psql(
    database,
    "SELECT encode(checksum, 'hex') FROM linex._sqlx_migrations WHERE version = 1;\n",
  );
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
    env: {
      ...process.env,
      LINEX_ENVIRONMENT: 'production',
      LINEX_DATABASE_URL: runtimeUrl,
      LINEX_DATABASE_MIGRATION_URL: migrationUrl,
    },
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

  const testEnvironment = {
    ...process.env,
    LINEX_TEST_DATABASE_RUNTIME_URL: runtimeUrl,
    LINEX_TEST_DATABASE_MIGRATION_URL: migrationUrl,
    LINEX_TEST_DATABASE_RUNTIME_BAD_CA_URL: runtimeBadCaUrl,
    LINEX_TEST_DATABASE_MIGRATION_BAD_CA_URL: migrationBadCaUrl,
    LINEX_TEST_DATABASE_RUNTIME_BAD_HOST_URL: runtimeBadHostUrl,
    LINEX_TEST_DATABASE_MIGRATION_BAD_HOST_URL: migrationBadHostUrl,
  };
  const inventory = run(
    'cargo',
    ['test', '-p', 'linex-persistence-postgres', 'postgres_m2_', '--', '--list', '--ignored'],
    { env: testEnvironment, timeout: 120_000 },
  );
  const cases = inventory
    .split('\n')
    .filter((line) => line.includes('postgres_m2_') && line.includes(': test'));
  if (cases.length !== 4)
    fail(`expected exactly four PostgreSQL contract entry points, found ${cases.length}`);

  const testOutput = run(
    'cargo',
    [
      'test',
      '-p',
      'linex-persistence-postgres',
      'postgres_m2_',
      '--',
      '--ignored',
      '--nocapture',
      '--test-threads=1',
    ],
    { env: testEnvironment, timeout: 300_000 },
  );
  if (!testOutput.includes('4 passed'))
    fail('PostgreSQL suite did not execute all four contract entry points');
  assertNoCanary(testOutput, 'PostgreSQL test output');

  for (const generated of [
    'openapi/manager-v1.json',
    'manager-ui/src/lib/api/generated/client.gen.ts',
    'manager-ui/src/lib/api/generated/types.gen.ts',
  ]) {
    assertNoCanary(readFileSync(join(root, generated), 'utf8'), generated);
  }

  run('docker', ['stop', container], { timeout: 30_000 });
  const liveWithoutDatabase = await fetch(`http://127.0.0.1:${managerPort}/health/live`);
  const readyWithoutDatabase = await fetch(`http://127.0.0.1:${managerPort}/health/ready`);
  if (liveWithoutDatabase.status !== 200 || readyWithoutDatabase.status !== 503) {
    fail('database loss did not preserve liveness 200 and readiness 503');
  }
  assertNoCanary(await readyWithoutDatabase.text(), 'unavailable readiness response');
  await stopServe();
  assertNoCanary(serveOutput.join(''), 'Manager serve output');

  console.log(
    'PostgreSQL 18.6 migration, role, RLS, readiness, TLS, and cleanup contracts passed.',
  );
}

try {
  await main();
} finally {
  await stopServe();
  cleanup();
}
