import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  catalogReferenceSites,
  checkRepository,
  observeRepository,
  parseRoutineReferences,
  parseRoutineDefinition,
  splitSqlStatements,
  validateM2rFinalState,
  validateM2rRetiredDebtMaximum,
  validateMigrationPolicy,
  validateProductionRustFile,
  validateProductionRustSource,
  validateRustDebtMaximum,
} from '../../tooling/checks/postgres-boundary.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const policy = JSON.parse(
  readFileSync(`${root}/tooling/policies/postgres-boundary-policy.json`, 'utf8'),
);
const observations = JSON.parse(
  readFileSync(`${root}/tooling/policies/postgres-boundary-observations.json`, 'utf8'),
);

const safeHelperContract = {
  allowed_builtin_calls: [],
  allowed_helper_calls: [],
  language: 'sql',
  search_path: 'pg_catalog',
  security: 'invoker',
  volatility: 'stable',
};

function migration(source, options) {
  return validateMigrationPolicy([{ path: 'fixture.sql', source }], options);
}

test('actual PostgreSQL routine, trigger, policy, grant, and Rust caller boundary passes', () => {
  checkRepository();
});

test('operations helper security modes match the canonical ADR-0016 manifest', () => {
  const guide = readFileSync(`${root}/docs/operations/postgresql.md`, 'utf8');
  const block = guide.match(
    /<!-- postgres-helper-security-modes:start -->([\s\S]*?)<!-- postgres-helper-security-modes:end -->/u,
  );
  assert.ok(block, 'operations guide must contain the helper security-mode contract');
  const documented = [
    ...block[1].matchAll(/\|[ \t]*`([^`]+)`[ \t]*\|[ \t]*`SECURITY (INVOKER|DEFINER)`[ \t]*\|/gu),
  ]
    .map(([, identity, security]) => [identity, security.toLowerCase()])
    .sort(([left], [right]) => left.localeCompare(right));
  const canonical = policy.rls_helper_maximum
    .map(({ identity, security }) => [identity, security])
    .sort(([left], [right]) => left.localeCompare(right));
  assert.deepEqual(documented, canonical);
  assert.deepEqual(
    documented.filter(([, security]) => security === 'definer'),
    [['linex.context_user_is_active()/function', 'definer']],
  );
});

test('fixed M2R.1 policy remains immutable while generated evidence includes later configuration, workflow and credential policies', () => {
  assert.deepEqual(policy.rls_helper_maximum.map((helper) => helper.identity).sort(), [
    'linex.can_access_organization(uuid)/function',
    'linex.context_bootstrap_operation()/function',
    'linex.context_can_access_user(uuid)/function',
    'linex.context_is_valid()/function',
    'linex.context_organization_id()/function',
    'linex.context_user_id()/function',
    'linex.context_user_is_active()/function',
    'linex.current_user_has_project_access(uuid,uuid)/function',
    'linex.current_user_is_member(uuid)/function',
    'linex.current_user_is_owner(uuid)/function',
    'linex.try_uuid_v7(text)/function',
  ]);
  assert.deepEqual(Object.keys(policy.temporary_debt.routine_maximum_definitions).sort(), [
    'linex.delete_expired_organization_idempotency(uuid,uuid,bytea)/function',
    'linex.delete_expired_platform_idempotency(uuid,bytea)/function',
    'linex.delete_expired_project_role_idempotency(uuid,uuid,text,bytea)/function',
    'linex.eligible_user_by_verified_email(text)/function',
    'linex.enforce_assignable_project_membership()/function',
    'linex.enforce_owner_has_no_project_assignments()/function',
    'linex.lock_session_user(uuid)/function',
    'linex.purge_expired_organization_idempotency(integer)/function',
    'linex.purge_expired_platform_idempotency(integer)/function',
    'linex.purge_expired_sessions(integer)/function',
  ]);
  assert.equal(Object.keys(policy.temporary_debt.trigger_maximum_occurrences).length, 2);
  assert.equal(observations.generated, true);
  assert.equal(observations.authority, 'tooling/policies/postgres-boundary-policy.json');
  assert.equal(observations.routine_definitions.length, 15);
  assert.equal(observations.trigger_definitions.length, 0);
  assert.equal(observations.rust_call_sites.length, 0);
  assert.equal(observations.rls_policy_references.length, 292);
  assert.equal(observations.final_rls_policies.length, 285);
  assert.deepEqual(
    observations.final_rls_policies
      .filter(({ table }) => table === 'linex.secret_oci_check_targets')
      .map(({ name }) => name)
      .sort(),
    ['secret_oci_check_targets_owner', 'secret_oci_check_targets_read'],
  );
  assert.ok(
    observations.final_rls_policies.some(
      ({ table, name }) =>
        table === 'linex.secret_value_envelopes' && name === 'secret_value_envelopes_oci_check',
    ),
  );
  assert.deepEqual(
    observations.final_rls_policies
      .filter(({ table }) => table === 'linex.codex_refresh_current')
      .map(({ name }) => name)
      .sort(),
    [
      'codex_refresh_execution_read',
      'codex_refresh_insert',
      'codex_refresh_owner_read',
      'codex_refresh_rotation',
      'codex_refresh_update',
    ],
  );
  assert.deepEqual(
    observations.final_rls_policies
      .filter(({ table }) => table === 'linex.codex_device_attempts')
      .map(({ name }) => name)
      .sort(),
    [
      'codex_attempts_actor',
      'codex_attempts_cleanup_read',
      'codex_attempts_cleanup_update',
      'codex_attempts_rotation_read',
      'codex_attempts_rotation_update',
    ],
  );
  assert.deepEqual(
    observations.final_rls_policies
      .filter(({ table }) => table === 'linex.project_task_git_bindings')
      .map(({ name }) => name)
      .sort(),
    [
      'project_task_git_bindings_invalidate',
      'project_task_git_bindings_read',
      'project_task_git_bindings_record',
      'project_task_git_bindings_replace',
    ],
  );
  assert.equal(observations.routine_grants.length, 22);
  assert.equal(observations.catalog_references.length, 17);
  assert.equal(
    observations.routine_definitions.filter(
      (routine) => routine.disposition === 'rls_only_candidate',
    ).length,
    15,
  );
  assert.equal(
    observations.routine_definitions.filter((routine) => routine.disposition === 'remove_in_m2r')
      .length,
    0,
  );
});

test('the checker-side ADR anchor rejects edits to the fixed policy itself', () => {
  for (const mutate of [
    (candidate) => {
      candidate.rls_helper_maximum[0].identity = 'linex.equal_count_swap(uuid)/function';
    },
    (candidate) => {
      delete candidate.temporary_debt.routine_maximum_definitions[
        'linex.lock_session_user(uuid)/function'
      ];
      candidate.temporary_debt.routine_maximum_definitions[
        'linex.equal_count_swap(uuid)/function'
      ] = 1;
    },
    (candidate) => {
      candidate.temporary_debt.rust_call_site_maximum[0] =
        candidate.temporary_debt.rust_call_site_maximum[0].replace(
          'lock_session_user',
          'equal_count_swap',
        );
    },
  ]) {
    const candidate = structuredClone(policy);
    mutate(candidate);
    assert.throws(
      () => observeRepository(candidate),
      /does not match the fixed ADR-0016 enforcement anchor/,
    );
  }
});

test('generated evidence cannot authorize equal-count routine or caller swaps', () => {
  assert.throws(
    () =>
      migration(
        'CREATE FUNCTION linex.new_helper(value uuid) RETURNS boolean LANGUAGE sql RETURN true;',
        {
          allowedRoutines: policy.rls_helper_maximum.map((helper) => ({
            helper_contract: helper,
            identity: helper.identity,
            maximum_definitions: helper.maximum_definitions,
          })),
        },
      ),
    /non-allowlisted routine linex\.new_helper\(uuid\)\/function/,
  );

  const [classification, , path, sql_sha256] =
    policy.temporary_debt.rust_call_site_maximum[0].split('|');
  const approved = {
    classification,
    path,
    sql_sha256,
    calls: { lock_session_user: 1 },
  };
  assert.doesNotThrow(() => validateRustDebtMaximum([approved], policy));
  assert.throws(
    () => validateRustDebtMaximum([{ ...approved, calls: { new_helper: 1 } }], policy),
    /delete-only maximum.*new_helper=1/,
  );
  assert.throws(() => validateRustDebtMaximum([approved, approved], policy), /delete-only maximum/);
});

test('generated evidence cannot reauthorize any debt after the fixed M2R final boundary', () => {
  const finalState = {
    routines: observations.routine_definitions,
    rust_calls: [],
    triggers: [],
  };
  assert.doesNotThrow(() => validateM2rFinalState(finalState));

  const [, retiredRoutineHash] = policy.temporary_debt.routine_definition_maximum
    .find((entry) => entry.startsWith('linex.lock_session_user(uuid)/function|'))
    .split('|');
  const retiredRoutine = {
    argument_types: ['uuid'],
    definition_sha256: retiredRoutineHash,
    kind: 'function',
    line: 1,
    migration: 'migrations/00000000000004_server_side_sessions.sql',
    name: 'lock_session_user',
    schema: 'linex',
    security: 'invoker',
  };
  assert.doesNotThrow(() =>
    validateM2rRetiredDebtMaximum(
      { routines: [retiredRoutine], rust_calls: [], triggers: [] },
      policy,
    ),
  );
  assert.throws(
    () =>
      validateM2rFinalState({
        ...finalState,
        routines: [...finalState.routines, retiredRoutine],
      }),
    /outside the fixed M2R final RLS-helper set.*lock_session_user/,
  );

  const [retiredTriggerName, retiredTriggerHash] =
    policy.temporary_debt.trigger_definition_maximum[0].split('|');
  const retiredTrigger = {
    definition_sha256: retiredTriggerHash,
    line: 1,
    migration: 'migrations/00000000000007_project_roles_authorization_kernel.sql',
    name: retiredTriggerName,
  };
  assert.doesNotThrow(() =>
    validateM2rRetiredDebtMaximum(
      { routines: [], rust_calls: [], triggers: [retiredTrigger] },
      policy,
    ),
  );
  assert.throws(
    () =>
      validateM2rFinalState({
        ...finalState,
        triggers: [retiredTrigger],
      }),
    /reintroduces a trigger after the fixed M2R final boundary/,
  );

  for (const [maximum, calls] of [
    [policy.temporary_debt.rust_call_site_maximum[0], { lock_session_user: 1 }],
    [
      policy.temporary_debt.rust_call_site_maximum.find((entry) =>
        entry.includes('|readiness_direct_rls_call|'),
      ),
      { can_access_organization: 2, context_is_valid: 1 },
    ],
  ]) {
    const [classification, , path, sql_sha256] = maximum.split('|');
    const retiredCall = { calls, classification, path, sql_sha256 };
    assert.doesNotThrow(() =>
      validateM2rRetiredDebtMaximum(
        { routines: [], rust_calls: [retiredCall], triggers: [] },
        policy,
      ),
    );
    assert.throws(
      () => validateM2rFinalState({ ...finalState, rust_calls: [retiredCall] }),
      /directly calls a PostgreSQL routine after the fixed M2R final boundary/,
    );
  }
});

test('unknown application-callable functions and procedures are rejected', () => {
  assert.throws(
    () =>
      migration(`
        CREATE FUNCTION linex.unreviewed(value uuid)
        RETURNS boolean LANGUAGE sql RETURN true;
      `),
    /fixture\.sql:2 defines non-allowlisted routine linex\.unreviewed\(uuid\)\/function/,
  );
  assert.throws(
    () =>
      migration(`
        CREATE PROCEDURE linex.unreviewed()
        LANGUAGE sql AS $$ SELECT 1 $$;
      `),
    /linex\.unreviewed\(\)\/procedure/,
  );
});

test('a new overload of a known routine is a distinct rejected routine', () => {
  assert.throws(
    () =>
      migration(
        `CREATE FUNCTION linex.known(value text) RETURNS boolean LANGUAGE sql RETURN true;`,
        {
          allowedRoutines: [{ identity: 'linex.known(uuid)/function' }],
        },
      ),
    /linex\.known\(text\)\/function/,
  );
});

test('CREATE OR REPLACE is normalized as another definition of one identity', () => {
  const observed = migration(
    `
      CREATE FUNCTION linex.reviewed(value uuid)
      RETURNS boolean LANGUAGE sql STABLE SECURITY INVOKER
      SET search_path = pg_catalog RETURN true;
      CREATE OR REPLACE FUNCTION linex.reviewed(value uuid)
      RETURNS boolean LANGUAGE sql STABLE SECURITY INVOKER
      SET search_path = pg_catalog RETURN false;
    `,
    {
      allowedRoutines: [
        {
          identity: 'linex.reviewed(uuid)/function',
          maximum_definitions: 2,
          helper_contract: safeHelperContract,
        },
      ],
    },
  );
  assert.equal(observed.routines.length, 2);
  assert.equal(observed.routines[1].or_replace, true);
  assert.equal(observed.routines[0].name, observed.routines[1].name);
});

for (const [kind, statement, expected] of [
  [
    'ordinary',
    'CREATE TRIGGER changed BEFORE INSERT OR UPDATE ON linex.items FOR EACH ROW EXECUTE FUNCTION linex.enforce();',
    /non-allowlisted ordinary trigger changed/,
  ],
  [
    'constraint',
    'CREATE CONSTRAINT TRIGGER checked AFTER INSERT ON linex.items DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION linex.enforce();',
    /non-allowlisted constraint trigger checked/,
  ],
  [
    'event',
    "CREATE EVENT TRIGGER ddl_guard ON ddl_command_start WHEN TAG IN ('DROP FUNCTION') EXECUTE FUNCTION linex.guard();",
    /non-allowlisted event trigger ddl_guard/,
  ],
]) {
  test(`${kind} triggers are detected and rejected`, () => {
    assert.throws(() => migration(statement), expected);
  });
}

test('SECURITY DEFINER helpers require the declared fixed safe search_path', () => {
  assert.throws(
    () =>
      migration(
        `
          CREATE FUNCTION linex.recursion_guard(value uuid)
          RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER RETURN true;
        `,
        {
          allowedRoutines: [
            {
              identity: 'linex.recursion_guard(uuid)/function',
              helper_contract: { ...safeHelperContract, security: 'definer' },
            },
          ],
        },
      ),
    /lacks required safe search_path/,
  );
});

test('RLS helper return types are part of the fixed catalog contract', () => {
  assert.throws(
    () =>
      migration(
        `CREATE FUNCTION linex.predicate() RETURNS text LANGUAGE sql STABLE SECURITY INVOKER
         SET search_path = pg_catalog RETURN 'not a predicate';`,
        {
          allowedRoutines: [
            {
              identity: 'linex.predicate()/function',
              helper_contract: { ...safeHelperContract, return_type: 'boolean' },
            },
          ],
        },
      ),
    /return_type=text, expected boolean/,
  );
});

test('RLS helper DML, dynamic SQL, and business-routine calls are rejected', () => {
  for (const [body, expected] of [
    ['DELETE FROM linex.items WHERE id = value;', /forbidden helper DML/],
    ["EXECUTE 'SELECT true';", /dynamic SQL in a stored routine/],
    ['RETURN linex.perform_business_transition(value);', /calls non-reviewed RLS helper/],
  ]) {
    assert.throws(
      () =>
        migration(
          `
            CREATE FUNCTION linex.helper(value uuid)
            RETURNS boolean LANGUAGE plpgsql STABLE SECURITY INVOKER
            SET search_path = pg_catalog AS $$ BEGIN ${body} RETURN true; END; $$;
          `,
          {
            allowedRoutines: [
              {
                identity: 'linex.helper(uuid)/function',
                helper_contract: { ...safeHelperContract, language: 'plpgsql' },
              },
            ],
          },
        ),
      expected,
    );
  }
});

test('SQL comments and quoted examples do not create routine definitions', () => {
  const source = `
    -- CREATE FUNCTION linex.comment_decoy() RETURNS void LANGUAGE sql RETURN;
    /* CREATE PROCEDURE linex.block_decoy() LANGUAGE sql AS $$ SELECT 1 $$; */
    SELECT 'CREATE TRIGGER quoted_decoy BEFORE INSERT ON linex.items EXECUTE FUNCTION linex.decoy()';
  `;
  const observed = migration(source);
  assert.deepEqual(observed, { final_policies: [], routines: [], triggers: [] });
});

test('routine parser normalizes identity arguments independently from argument names', () => {
  const [statement] = splitSqlStatements(
    `CREATE FUNCTION linex.sample(IN first uuid, OUT ignored text, second int4)
     RETURNS record LANGUAGE sql RETURN ROW(first, second);`,
    'fixture.sql',
  );
  const routine = parseRoutineDefinition(statement);
  assert.deepEqual(routine.argument_types, ['uuid', 'integer']);
});

test('new Rust callers to legacy routines are rejected across SQLx forms', () => {
  for (const source of [
    'sqlx::query("SELECT linex.lock_session_user($1)");',
    'sqlx::query_as(r#"SELECT * FROM linex.eligible_user_by_verified_email($1)"#);',
    `sqlx::query_scalar(
       r#"SELECT
            linex.purge_expired_sessions($1)
          "#,
     );`,
    'const CLEANUP_SQL: &str = "SELECT linex.purge_expired_sessions($1)"; sqlx::query_scalar(CLEANUP_SQL);',
  ]) {
    assert.throws(
      () =>
        validateProductionRustSource(source, 'fixture.rs', {
          knownRoutineNames: [
            'lock_session_user',
            'eligible_user_by_verified_email',
            'purge_expired_sessions',
          ],
        }),
      /fixture\.rs:\d+ calls user-defined PostgreSQL routine/,
    );
  }
});

test('production calls to RLS-only helpers are identified separately', () => {
  assert.throws(
    () =>
      validateProductionRustSource(
        'sqlx::query_scalar(r#"SELECT linex.context_is_valid()"#);',
        'fixture.rs',
        {
          knownRoutineNames: ['context_is_valid'],
          rlsCandidateNames: ['context_is_valid'],
        },
      ),
    /calls RLS-only helper context_is_valid/,
  );
});

test('SQL comments and strings do not manufacture Rust routine callers', () => {
  assert.doesNotThrow(() =>
    validateProductionRustSource(
      `
        sqlx::query(r#"
          -- SELECT linex.legacy_call();
          SELECT 'linex.legacy_call()';
        "#);
      `,
      'fixture.rs',
      { knownRoutineNames: ['legacy_call'] },
    ),
  );
});

test('approved PostgreSQL mechanics remain accepted in production Rust SQL', () => {
  const source = `
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)");
    sqlx::query_scalar("SELECT pg_catalog.set_config('linex.context_mode', $1, true)");
    sqlx::query_scalar("SELECT transaction_timestamp(), clock_timestamp(), now()");
    sqlx::query(r#"
      SELECT id FROM linex.items WHERE id = $1 FOR UPDATE SKIP LOCKED
    "#);
    sqlx::query(r#"
      WITH expired AS (
        SELECT id FROM linex.items
        WHERE expires_at <= transaction_timestamp()
        ORDER BY expires_at LIMIT $1 FOR UPDATE SKIP LOCKED
      )
      DELETE FROM linex.items item USING expired
      WHERE item.id = expired.id
      RETURNING item.id
    "#);
    sqlx::query(r#"
      UPDATE linex.items SET revision = revision + 1
      WHERE id = $1 AND revision = $2 RETURNING revision
    "#);
    sqlx::query(r#"
      INSERT INTO linex.items (id, revision) VALUES ($1, 1)
      ON CONFLICT (id) DO NOTHING RETURNING id
    "#);
  `;
  assert.doesNotThrow(() => validateProductionRustSource(source, 'fixture.rs'));
});

test('catalog reference evidence changes when a compatibility reference is removed or added', () => {
  const identities = ['linex.eligible_user_by_verified_email(text)/function'];
  const original = `sqlx::query("SELECT pg_catalog.has_function_privilege(\
    current_user, 'linex.eligible_user_by_verified_email(text)', 'EXECUTE')");`;
  const observed = catalogReferenceSites(original, 'compatibility.rs', identities);
  assert.equal(observed.length, 1);
  assert.equal(observed[0].references[identities[0]], 1);
  assert.deepEqual(
    catalogReferenceSites(
      original.replace('eligible_user_by_verified_email', 'removed'),
      'compatibility.rs',
      identities,
    ),
    [],
  );
  assert.equal(
    catalogReferenceSites(`${original}\n${original}`, 'compatibility.rs', identities).length,
    2,
  );
});

test('quoted, mixed-quoted, case-folded, and spaced routine calls are detected', () => {
  for (const sql of [
    'SELECT "linex"."lock_session_user"($1)',
    'SELECT "linex" . lock_session_user ($1)',
    'SELECT linex . "lock_session_user" ($1)',
    'SELECT LiNeX.LoCk_SeSsIoN_UsEr($1)',
  ]) {
    const rust = `sqlx::query(${JSON.stringify(sql)});`;
    assert.throws(
      () =>
        validateProductionRustSource(rust, 'fixture.rs', {
          knownRoutineNames: ['lock_session_user'],
        }),
      /calls user-defined PostgreSQL routine lock_session_user/,
    );
  }
  assert.throws(
    () =>
      validateProductionRustSource(
        'sqlx::query("SELECT \\"LinEx\\".\\"lock_session_user\\"($1)");',
        'fixture.rs',
      ),
    /calls user-defined PostgreSQL routine LinEx\.lock_session_user/,
  );
});

test('quoted business-routine calls in helper bodies are rejected', () => {
  assert.throws(
    () =>
      migration(
        `CREATE FUNCTION linex.helper(value uuid)
         RETURNS boolean LANGUAGE sql STABLE SECURITY INVOKER
         SET search_path = pg_catalog
         RETURN "linex" . "perform_business_transition" (value);`,
        {
          allowedRoutines: [
            { identity: 'linex.helper(uuid)/function', helper_contract: safeHelperContract },
          ],
        },
      ),
    /calls non-reviewed RLS helper linex\.perform_business_transition/,
  );
});

test('SQLx analysis resolves concat, constants, include_str, and query files', () => {
  for (const source of [
    'sqlx::query(concat!("SELECT linex.lock_", "session_user($1)"));',
    'const SQL: &str = "SELECT linex.lock_session_user($1)"; sqlx::query(SQL);',
    'sqlx::query(include_str!("hidden.sql"));',
    'sqlx::query_file!("hidden.sql");',
  ]) {
    assert.throws(
      () =>
        validateProductionRustSource(source, 'fixture.rs', {
          includedFiles: {
            'hidden.sql': 'SELECT linex.lock_session_user($1)',
          },
          knownRoutineNames: ['lock_session_user'],
        }),
      /calls user-defined PostgreSQL routine lock_session_user/,
    );
  }
});

test('SQLx analysis rejects unresolved production SQL but ignores unrelated literals', () => {
  assert.throws(
    () => validateProductionRustSource('sqlx::query(dynamic_sql);', 'fixture.rs'),
    /passes unresolved dynamic SQL to SQLx/,
  );
  assert.doesNotThrow(() =>
    validateProductionRustSource(
      'let health = "service.health()"; tracing::info!(health);',
      'fixture.rs',
    ),
  );
});

test('SQLx query aliases fail closed instead of bypassing argument analysis', () => {
  for (const source of [
    'use sqlx as database; database::query("SELECT linex.hidden()");',
    'use sqlx::query; query("SELECT linex.hidden()");',
    'extern crate sqlx as database; database::query("SELECT linex.hidden()");',
  ]) {
    assert.throws(
      () => validateProductionRustSource(source, 'fixture.rs'),
      /must call SQLx query entry points through the sqlx:: namespace/,
    );
  }
});

test('compiled include! sources are recursively scanned regardless of suffix', (context) => {
  const directory = mkdtempSync(join(tmpdir(), 'linex-postgres-boundary-'));
  context.after(() => rmSync(directory, { recursive: true }));
  const entry = join(directory, 'lib.rs');
  writeFileSync(entry, 'include!("hidden.inc");\n');
  writeFileSync(
    join(directory, 'hidden.inc'),
    'sqlx::query("SELECT linex.lock_session_user($1)");\n',
  );
  assert.throws(
    () =>
      validateProductionRustFile(entry, {
        knownRoutineNames: ['lock_session_user'],
      }),
    /hidden\.inc:1 calls user-defined PostgreSQL routine lock_session_user/,
  );
});

test('#[path] Rust modules with nonstandard suffixes are scanned', (context) => {
  const directory = mkdtempSync(join(tmpdir(), 'linex-postgres-boundary-path-'));
  context.after(() => rmSync(directory, { recursive: true }));
  const entry = join(directory, 'lib.rs');
  writeFileSync(entry, '#[path = "hidden.inc"] mod hidden;\n');
  writeFileSync(
    join(directory, 'hidden.inc'),
    'fn hidden() { sqlx::query("SELECT linex.lock_session_user($1)"); }\n',
  );
  assert.throws(
    () =>
      validateProductionRustFile(entry, {
        knownRoutineNames: ['lock_session_user'],
      }),
    /hidden\.inc:1 calls user-defined PostgreSQL routine lock_session_user/,
  );
});

for (const [kind, statement] of [
  [
    'ordinary',
    'CREATE TRIGGER "SecondBusinessCheck" BEFORE INSERT ON linex.items FOR EACH ROW EXECUTE FUNCTION linex.enforce();',
  ],
  [
    'constraint',
    'CREATE CONSTRAINT TRIGGER "MixedCaseConstraint" AFTER INSERT ON linex.items DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION linex.enforce();',
  ],
  [
    'event',
    'CREATE EVENT TRIGGER "MixedCaseEvent" ON ddl_command_start WHEN TAG IN (\'DROP FUNCTION\') EXECUTE FUNCTION linex.guard();',
  ],
]) {
  test(`quoted mixed-case ${kind} trigger identifiers are parsed and rejected`, () => {
    assert.throws(
      () => migration(statement),
      new RegExp(
        `non-allowlisted ${kind} trigger MixedCase|non-allowlisted ${kind} trigger SecondBusinessCheck`,
      ),
    );
  });
}

for (const [kind, ddl] of [
  ['function', 'CREATE FUNCTION linex.hidden() RETURNS integer LANGUAGE SQL RETURN 1'],
  ['procedure', 'CREATE PROCEDURE linex.hidden() LANGUAGE SQL AS $body$ SELECT 1 $body$'],
  [
    'ordinary trigger',
    'CREATE TRIGGER hidden BEFORE INSERT ON linex.items EXECUTE FUNCTION linex.guard()',
  ],
  [
    'event trigger',
    'CREATE EVENT TRIGGER hidden ON ddl_command_start EXECUTE FUNCTION linex.guard()',
  ],
]) {
  test(`dynamic ${kind} DDL is rejected`, () => {
    const escaped = ddl.replaceAll("'", "''");
    assert.throws(
      () => migration(`DO $$ BEGIN EXECUTE '${escaped}'; END $$;`),
      /dynamic SQL in a procedural block/,
    );
  });
}

for (const [description, statement] of [
  ['security', 'ALTER FUNCTION linex.context_is_valid() SECURITY DEFINER;'],
  ['owner', 'ALTER FUNCTION linex.context_is_valid() OWNER TO another_role;'],
  ['volatility', 'ALTER FUNCTION linex.context_is_valid() VOLATILE;'],
  ['search path', 'ALTER FUNCTION linex.context_is_valid() SET search_path = public;'],
  ['policy', 'ALTER POLICY organizations_context_policy ON linex.organizations USING (true);'],
]) {
  test(`${description} catalog mutations fail closed`, () => {
    assert.throws(() => migration(statement), /unmodeled catalog mutation/);
  });
}

test('schema-wide and default routine grants fail closed', () => {
  for (const statement of [
    'GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA linex TO linex_runtime;',
    'ALTER DEFAULT PRIVILEGES IN SCHEMA linex GRANT EXECUTE ON FUNCTIONS TO linex_runtime;',
    'GRANT EXECUTE ON ROUTINE linex.context_is_valid() TO linex_runtime;',
  ]) {
    assert.throws(() => migration(statement), /unmodeled .*routine privileges/);
  }
});

test('quoted and multi-routine grants are parsed into exact catalog changes', () => {
  const [quoted] = splitSqlStatements(
    'GRANT EXECUTE ON FUNCTION "linex"."context_is_valid"() TO "linex_runtime";',
    'fixture.sql',
  );
  assert.deepEqual(parseRoutineReferences(quoted), [
    {
      action: 'grant',
      argument_types: [],
      grantee: 'linex_runtime',
      kind: 'function',
      line: 1,
      migration: 'fixture.sql',
      name: 'context_is_valid',
      schema: 'linex',
    },
  ]);
  const [multiple] = splitSqlStatements(
    'REVOKE EXECUTE ON FUNCTION linex.context_is_valid(), linex.context_user_id() FROM PUBLIC;',
    'fixture.sql',
  );
  assert.equal(parseRoutineReferences(multiple).length, 2);
});

test('RLS helpers are rejected outside policies and approved temporary routine debt', () => {
  const allowedRoutines = [
    {
      identity: 'linex.context_is_valid()/function',
      helper_contract: safeHelperContract,
    },
  ];
  for (const statement of [
    'SELECT linex.context_is_valid();',
    'CREATE VIEW linex.visible AS SELECT linex.context_is_valid();',
    'CREATE TABLE linex.with_default (allowed boolean DEFAULT linex.context_is_valid());',
    'CREATE TABLE linex.with_check (id integer CHECK (linex.context_is_valid()));',
  ]) {
    assert.throws(
      () => migration(statement, { allowedRoutines }),
      /uses RLS helper linex\.context_is_valid outside a policy/,
    );
  }
  assert.doesNotThrow(() =>
    migration('CREATE POLICY allowed ON linex.items USING (linex.context_is_valid());', {
      allowedRoutines,
    }),
  );
});

test('policy drops change the modeled final catalog state', () => {
  const created = migration('CREATE POLICY visible ON linex.items USING (true);');
  assert.equal(created.final_policies.length, 1);
  const removed = migration(`
    CREATE POLICY visible ON linex.items USING (true);
    DROP POLICY visible ON linex.items;
  `);
  assert.deepEqual(removed.final_policies, []);
});

test('single-quoted, escaped, and multiline helper bodies are decoded and inspected', () => {
  for (const body of [
    "AS 'BEGIN DELETE FROM linex.items; RETURN true; END'",
    "AS 'BEGIN RAISE NOTICE ''still inspected''; DELETE FROM linex.items; RETURN true; END'",
    "AS E'BEGIN RAISE NOTICE \\'still inspected\\';\\nDELETE FROM linex.items; RETURN true; END'",
    `AS 'BEGIN
      DELETE FROM linex.items;
      RETURN true;
    END'`,
    String.raw`AS E'BEGIN \u0044ELETE FROM linex.items; RETURN true; END'`,
    `AS 'BEGIN DE'
        'LETE FROM linex.items; RETURN true; END'`,
    `AS 'BEGIN DE' /* nested /* still trivia */
        */ 'LETE FROM linex.items; RETURN true; END'`,
  ]) {
    assert.throws(
      () =>
        migration(
          `CREATE FUNCTION linex.helper() RETURNS boolean LANGUAGE plpgsql STABLE
           SECURITY INVOKER SET search_path = pg_catalog ${body};`,
          {
            allowedRoutines: [
              {
                identity: 'linex.helper()/function',
                helper_contract: { ...safeHelperContract, language: 'plpgsql' },
              },
            ],
          },
        ),
      /contains forbidden helper DML/,
    );
  }
});

test('RLS helpers reject non-call side effects, row locks, and non-reviewed exception paths', () => {
  for (const [body, expected] of [
    ['SELECT true FROM linex.items FOR UPDATE', /forbidden helper row lock/],
    ["BEGIN NOTIFY changed, 'payload'; RETURN true; END", /signaling or session effect/],
    ['BEGIN CREATE TABLE hidden (id integer); RETURN true; END', /forbidden helper catalog DDL/],
    ["BEGIN RAISE EXCEPTION 'stop'; END", /forbidden helper RAISE statement/],
    ["BEGIN RAISE NOTICE 'signal'; RETURN true; END", /forbidden helper RAISE statement/],
    [
      'BEGIN RETURN true; EXCEPTION WHEN others THEN RETURN false; END',
      /non-reviewed helper exception handler/,
    ],
  ]) {
    assert.throws(
      () =>
        migration(
          `CREATE FUNCTION linex.helper() RETURNS boolean LANGUAGE plpgsql STABLE
           SECURITY INVOKER SET search_path = pg_catalog AS $$ ${body}; $$;`,
          {
            allowedRoutines: [
              {
                identity: 'linex.helper()/function',
                helper_contract: { ...safeHelperContract, language: 'plpgsql' },
              },
            ],
          },
        ),
      expected,
    );
  }

  assert.doesNotThrow(() =>
    migration(
      `CREATE FUNCTION linex.safe_parser() RETURNS boolean LANGUAGE plpgsql STABLE
       SECURITY INVOKER SET search_path = pg_catalog AS $$
         BEGIN RETURN true; EXCEPTION WHEN invalid_text_representation THEN RETURN false; END;
       $$;`,
      {
        allowedRoutines: [
          {
            identity: 'linex.safe_parser()/function',
            helper_contract: {
              ...safeHelperContract,
              allow_exception_handler: true,
              language: 'plpgsql',
            },
          },
        ],
      },
    ),
  );
});

test('RLS helpers permit only their reviewed read-only PostgreSQL builtins', () => {
  for (const builtin of [
    "pg_catalog.set_config('x', 'y', true)",
    'pg_catalog.pg_advisory_lock(1)',
    "pg_catalog.pg_notify('channel', 'payload')",
    'pg_catalog.pg_terminate_backend(1)',
  ]) {
    assert.throws(
      () =>
        migration(
          `CREATE FUNCTION linex.helper() RETURNS text LANGUAGE sql STABLE SECURITY INVOKER
           SET search_path = pg_catalog RETURN ${builtin};`,
          {
            allowedRoutines: [
              { identity: 'linex.helper()/function', helper_contract: safeHelperContract },
            ],
          },
        ),
      /calls non-reviewed PostgreSQL builtin/,
    );
  }
  assert.doesNotThrow(() =>
    migration(
      `CREATE FUNCTION linex.helper() RETURNS text LANGUAGE sql STABLE SECURITY INVOKER
       SET search_path = pg_catalog RETURN pg_catalog.current_setting('x', true);`,
      {
        allowedRoutines: [
          {
            identity: 'linex.helper()/function',
            helper_contract: {
              ...safeHelperContract,
              allowed_builtin_calls: ['pg_catalog.current_setting'],
            },
          },
        ],
      },
    ),
  );
});
