import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const bootstrap = join(root, 'deploy/compose/postgres/bootstrap.sh');
const credentialCanaries = {
  operator: 'operator_synthetic_bootstrap_canary',
  migration: 'migration_synthetic_bootstrap_canary',
  runtime: 'runtime_synthetic_bootstrap_canary',
};

function runBootstrap({ failUntil, failureStatus } = {}) {
  const temporary = mkdtempSync(join(tmpdir(), 'linex-postgres-bootstrap-test-'));
  const binaryDirectory = join(temporary, 'bin');
  const attemptFile = join(temporary, 'attempts');
  mkdirSync(binaryDirectory);

  const credentialFiles = {};
  for (const [name, value] of Object.entries(credentialCanaries)) {
    const path = join(temporary, `${name}-password`);
    writeFileSync(path, `${value}\n`, { mode: 0o600 });
    credentialFiles[name] = path;
  }
  writeFileSync(
    join(binaryDirectory, 'psql'),
    [
      '#!/bin/sh',
      'attempt=0',
      'if [ -f "$BOOTSTRAP_ATTEMPT_FILE" ]; then attempt=$(sed -n \'1p\' "$BOOTSTRAP_ATTEMPT_FILE"); fi',
      'attempt=$((attempt + 1))',
      'printf \'%s\\n\' "$attempt" > "$BOOTSTRAP_ATTEMPT_FILE"',
      'cat >/dev/null',
      'if [ "$attempt" -le "$PSQL_FAIL_UNTIL" ]; then exit "$PSQL_FAILURE_STATUS"; fi',
      'exit 0',
      '',
    ].join('\n'),
    { mode: 0o755 },
  );
  writeFileSync(join(binaryDirectory, 'sleep'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });

  try {
    const result = spawnSync('/bin/sh', [bootstrap], {
      cwd: root,
      encoding: 'utf8',
      env: {
        ...process.env,
        PATH: `${binaryDirectory}:${process.env.PATH}`,
        BOOTSTRAP_ATTEMPT_FILE: attemptFile,
        POSTGRES_OPERATOR_PASSWORD_FILE: credentialFiles.operator,
        POSTGRES_MIGRATION_PASSWORD_FILE: credentialFiles.migration,
        POSTGRES_RUNTIME_PASSWORD_FILE: credentialFiles.runtime,
        PSQL_FAIL_UNTIL: String(failUntil ?? 0),
        PSQL_FAILURE_STATUS: String(failureStatus ?? 2),
      },
    });
    const output = `${result.stdout ?? ''}${result.stderr ?? ''}`;
    for (const canary of Object.values(credentialCanaries)) {
      assert(!output.includes(canary), 'bootstrap diagnostics exposed a credential canary');
    }
    const attempts = readFileSync(attemptFile, 'utf8').trim();
    return { ...result, attempts, output };
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
}

test('PostgreSQL bootstrap retries a transient connection failure', () => {
  const result = runBootstrap({ failUntil: 1, failureStatus: 2 });
  assert.equal(result.status, 0, result.output);
  assert.equal(result.attempts, '2');
  assert.match(result.output, /connection unavailable; retrying after attempt 1\/10/);
  assert.match(result.output, /roles satisfy the ADR-0006 bootstrap contract/);
});

test('PostgreSQL bootstrap does not retry SQL or role-contract failures', () => {
  const result = runBootstrap({ failUntil: 10, failureStatus: 3 });
  assert.equal(result.status, 3, result.output);
  assert.equal(result.attempts, '1');
  assert.match(result.output, /non-retryable database error/);
});

test('PostgreSQL bootstrap bounds persistent connection retries', () => {
  const result = runBootstrap({ failUntil: 10, failureStatus: 2 });
  assert.equal(result.status, 2, result.output);
  assert.equal(result.attempts, '10');
  assert.match(result.output, /stable database connection after 10 attempts/);
});

test('PostgreSQL bootstrap reports unreadable credentials without invoking psql', () => {
  const temporary = mkdtempSync(join(tmpdir(), 'linex-postgres-bootstrap-credential-test-'));
  const binaryDirectory = join(temporary, 'bin');
  const psqlMarker = join(temporary, 'psql-invoked');
  const operator = join(temporary, 'operator');
  const migration = join(temporary, 'migration');
  mkdirSync(binaryDirectory);
  writeFileSync(
    join(binaryDirectory, 'psql'),
    '#!/bin/sh\nprintf \'invoked\\n\' > "$BOOTSTRAP_PSQL_MARKER"\nexit 99\n',
    { mode: 0o755 },
  );
  writeFileSync(operator, `${credentialCanaries.operator}\n`, { mode: 0o600 });
  writeFileSync(migration, `${credentialCanaries.migration}\n`, { mode: 0o600 });
  try {
    const result = spawnSync('/bin/sh', [bootstrap], {
      cwd: root,
      encoding: 'utf8',
      env: {
        ...process.env,
        PATH: `${binaryDirectory}:${process.env.PATH}`,
        BOOTSTRAP_PSQL_MARKER: psqlMarker,
        POSTGRES_OPERATOR_PASSWORD_FILE: operator,
        POSTGRES_MIGRATION_PASSWORD_FILE: migration,
        POSTGRES_RUNTIME_PASSWORD_FILE: join(temporary, 'missing-runtime'),
      },
    });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /runtime credential file is unreadable/);
    assert.equal(existsSync(psqlMarker), false);
    for (const canary of Object.values(credentialCanaries)) {
      assert(!`${result.stdout}${result.stderr}`.includes(canary));
    }
  } finally {
    rmSync(temporary, { recursive: true, force: true });
  }
});
