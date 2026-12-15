import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';
import type {
  ProjectSettingsDto,
  SettingsDefaultsDto,
  SettingsRevisionResponse,
} from '../../src/lib/api/generated/types.gen';
const runtimeErrors = new WeakMap<Page, string[]>();
test.beforeEach(({ page }) => {
  const errors: string[] = [];
  runtimeErrors.set(page, errors);
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    if (message.type() === 'warning' && message.text().includes('[svelte]'))
      errors.push(message.text());
  });
});
test.afterEach(({ page }) => {
  expect(runtimeErrors.get(page)).toEqual([]);
});
const manager = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const ui = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const id = (n: number) => `01991e31-6b31-7000-8000-${n.toString().padStart(12, '0')}`;
const org = id(1),
  beta = id(2),
  project = id(101),
  otherProject = id(102);
const timestamp = '2026-10-28T12:00:00Z';
const url = (organization = org, selected = project, admin = false) =>
  `/${admin ? 'admin/' : ''}organizations/${organization}/projects/${selected}/settings`;
const api = (organization = org, selected = project, admin = false) =>
  `${manager}/api/v1${url(organization, selected, admin)}`;
const inherit = () => ({ mode: 'inherit' as const });
const defaults: SettingsDefaultsDto = {
  format_version: 1,
  trigger_label: 'linex',
  target_branch: 'main',
  workflow_files: 'reject',
  merge_method: 'squash',
  delete_merged_branch: true,
  public_recursive_submodules: false,
  machine: null,
  agent_instructions: '',
  script_timeouts: [1200, 600, 1800, 300],
  timeout_min_seconds: 1,
  timeout_max_seconds: 7200,
  evidence_policy: 'auto',
  retention_days: 30,
  concurrency: 1,
};
function requested(): ProjectSettingsDto {
  return {
    trigger_label: inherit(),
    in_progress_state: null,
    done_state: null,
    target_branch: inherit(),
    workflow_files: inherit(),
    merge_method: inherit(),
    delete_merged_branch: inherit(),
    public_recursive_submodules: inherit(),
    machine: inherit(),
    codex_model: null,
    reasoning_effort: null,
    agent_instructions: { mode: 'override', value: 'Saved instructions' },
    bootstrap: { body: '', timeout_seconds: inherit() },
    app_start: { body: '', timeout_seconds: inherit() },
    validation: { body: 'pnpm test', timeout_seconds: inherit() },
    app_stop: { body: '', timeout_seconds: inherit() },
    evidence_policy: inherit(),
    retention_days: inherit(),
    concurrency: inherit(),
    secrets: [],
  };
}
function revision(number = 2, version = 4, values = requested()): SettingsRevisionResponse {
  return {
    id: id(200 + number),
    number,
    revision: version,
    grant_generation: 1,
    author_user_id: id(9000),
    created_at: timestamp,
    requested: values,
    defaults,
    mappings: null,
    effective: {
      trigger_label: 'linex',
      plane_automation_identity: values.plane_automation_identity,
      in_progress_state: null,
      done_state: null,
      target_branch: 'main',
      workflow_files: 'reject',
      merge_method: 'squash',
      delete_merged_branch: true,
      public_recursive_submodules: false,
      machine: null,
      codex_model: null,
      reasoning_effort: null,
      agent_instructions:
        values.agent_instructions.mode === 'override' ? values.agent_instructions.value : '',
      bootstrap: { body: values.bootstrap.body, timeout_seconds: 1200 },
      app_start: { body: values.app_start.body, timeout_seconds: 600 },
      validation: { body: values.validation.body, timeout_seconds: 1800 },
      app_stop: { body: values.app_stop.body, timeout_seconds: 300 },
      evidence_policy: 'auto',
      retention_days: 30,
      concurrency: 1,
      secrets: values.secrets,
    },
  };
}
const membership = (organization: string, role = 'owner') => ({
  id: organization,
  display_name: organization === org ? 'Engineering' : 'Other organization',
  state: 'active',
  revision: 1,
  created_at: timestamp,
  updated_at: timestamp,
  suspended_at: null,
  membership_id: id(organization === org ? 10 : 11),
  role,
  membership_revision: 1,
  membership_created_at: timestamp,
});
const summary = (selected = project, name = 'Settings project') => ({
  id: selected,
  display_name: name,
  state: 'draft',
  revision: 4,
  created_at: timestamp,
  updated_at: timestamp,
});
const failure = (code = 'forbidden') => ({
  error: { code, message: 'Safe failure', request_id: id(9001) },
});
async function json(
  route: Route,
  body: unknown,
  status = 200,
  extraHeaders: Record<string, string> = {},
) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': ui,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, POST, PATCH, DELETE, OPTIONS',
      'access-control-allow-headers': 'Content-Type, X-CSRF-Token, If-Match, X-Linex-Admin-Reason',
      'access-control-expose-headers': 'X-Linex-Validation-Field',
      ...extraHeaders,
    },
    body: status === 204 ? undefined : JSON.stringify(body),
  });
}
async function fixture(
  page: Page,
  options: {
    admin?: boolean;
    denied?: boolean;
    conflict?: boolean;
    automationIdentity?: string;
  } = {},
) {
  let head = options.automationIdentity
    ? revision(2, 4, { ...requested(), plane_automation_identity: options.automationIdentity })
    : revision();
  const old = revision(1, 3, {
    ...requested(),
    agent_instructions: { mode: 'override', value: 'Historical instructions' },
  });
  const mutations: {
    body: { expected_settings_number: number | null; requested: ProjectSettingsDto };
    headers: Record<string, string>;
    path: string;
  }[] = [];
  let settingsReads = 0;
  await page.route(`${manager}/api/v1/**`, async (route) => {
    const request = route.request(),
      path = new URL(request.url()).pathname;
    if (request.method() === 'OPTIONS') return json(route, null, 204);
    if (path === '/api/v1/me')
      return json(route, {
        id: id(9000),
        github_login: 'settings-user',
        display_name: 'Settings user',
        invitation_eligible: true,
        organization_access: 'available',
        platform_administrator: options.admin ?? false,
        verified_email_status: 'available',
      });
    if (path === '/api/v1/me/organizations')
      return json(route, { items: [membership(org), membership(beta)], next_cursor: null });
    if (path === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (path.endsWith('/secret-grants')) {
      const fixture = (grant: number, version: number) => ({
        id: id(grant),
        created_at: timestamp,
        revoked_at: null,
        scope: { kind: 'agent_environment', stages: ['bootstrap', 'validation'] },
        secret: {
          id: id(grant + 1000),
          display_name: 'Synthetic environment value',
          kind: 'agent_environment',
          revision: 1,
          current_version_id: id(version),
          created_at: timestamp,
          removed_at: null,
        },
      });
      return json(route, { items: [fixture(501, 502), fixture(503, 504)], next_cursor: null });
    }
    if (path.endsWith('/settings/history'))
      return json(route, { items: [head, old], next_cursor: null });
    if (path.endsWith('/settings') && request.method() === 'GET') {
      settingsReads += 1;
      return json(route, { revision: head.revision, head, defaults, initial: requested() });
    }
    if (path.endsWith('/settings') && request.method() === 'PATCH') {
      const body = request.postDataJSON();
      mutations.push({ body, headers: request.headers(), path });
      if (options.conflict) return json(route, failure('revision_conflict'), 412);
      if (body.requested.plane_automation_identity === 'invalid-uuid')
        return json(route, failure('validation_failed'), 422, {
          'X-Linex-Validation-Field': 'plane_automation_identity',
        });
      head = revision(head.number + 1, head.revision + 1, body.requested);
      return json(route, head);
    }
    if (path.endsWith('/provider-choices')) return json(route, { items: [], next_cursor: null });
    if (path.endsWith('/projects'))
      return json(route, {
        items: [summary(otherProject, 'Other tenant project')],
        next_cursor: null,
      });
    if (path.includes('/projects/'))
      return options.denied
        ? json(route, failure(), 403)
        : json(route, {
            project: summary(path.includes(otherProject) ? otherProject : project),
            mappings: null,
            readiness_blockers: [
              'plane_setup_pending',
              'codex_credential_pending',
              'machine_selection_pending',
              'secret_validation_pending',
            ],
          });
    if (/\/organizations\/[^/]+$/.test(path))
      return json(route, membership(path.endsWith(beta) ? beta : org));
    return json(route, failure('not_found'), 404);
  });
  return { mutations, reads: () => settingsReads, head: () => head };
}
async function open(page: Page) {
  await page.goto(url());
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toBeVisible();
}
async function gate() {
  let release!: () => void, started!: () => void, finished!: () => void;
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const began = new Promise<void>((resolve) => {
    started = resolve;
  });
  const done = new Promise<void>((resolve) => {
    finished = resolve;
  });
  return { release, started, finished, wait, began, done };
}

test('settings save preserves explicit overrides, uses numeric preconditions and exposes immutable history with keyboard and axe', async ({
  page,
}) => {
  const state = await fixture(page);
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await open(page);
  await page
    .getByRole('combobox', { name: 'Artifact retention days source' })
    .selectOption('override');
  const retention = page.getByRole('spinbutton', { name: 'Artifact retention days', exact: true });
  await retention.focus();
  await retention.press('ControlOrMeta+A');
  await retention.press('4');
  await retention.press('5');
  await page
    .getByRole('textbox', { name: 'Agent instructions', exact: true })
    .fill('New instructions');
  await page
    .getByRole('textbox', { name: 'Validation script', exact: true })
    .fill('pnpm test\nprintf done');
  await page.getByRole('button', { name: 'Save settings revision' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations).toHaveLength(1);
  expect(state.mutations[0].headers['if-match']).toBe('"rev-4"');
  expect(state.mutations[0].headers['x-csrf-token']).toBe('c'.repeat(43));
  expect(state.mutations[0].body.expected_settings_number).toBe(2);
  expect(state.mutations[0].body.requested.retention_days).toEqual({ mode: 'override', value: 45 });
  expect(state.mutations[0].body.requested.merge_method).toEqual({ mode: 'inherit' });
  await page.getByRole('button', { name: 'View revision 1', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(
    page
      .getByRole('region', { name: 'Settings revision 1' })
      .getByRole('textbox', { name: 'Effective settings JSON' }),
  ).toHaveValue(/Historical instructions/);
  await expect(page.getByRole('textbox', { name: 'Agent instructions', exact: true })).toHaveValue(
    'New instructions',
  );
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  expect(errors).toEqual([]);
});

test('the Plane automation account survives unrelated saves and supports replacement and removal', async ({
  page,
}) => {
  const existing = '60000000-0000-4000-8000-000000000001';
  const replacement = '60000000-0000-4000-8000-000000000002';
  const state = await fixture(page, { automationIdentity: existing });
  await open(page);
  const account = page.getByRole('textbox', { name: 'Plane automation account ID (optional)' });
  const save = page.getByRole('button', { name: 'Save settings revision' });
  await expect(account).toHaveValue(existing);
  await page
    .getByRole('textbox', { name: 'Agent instructions', exact: true })
    .fill('Updated notes');
  await save.click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[0].body.requested.plane_automation_identity).toBe(existing);

  await account.fill('invalid-uuid');
  await save.click();
  await expect(page.getByText('Enter a valid Plane user UUID.', { exact: true })).toBeVisible();
  await expect(account).toHaveAttribute('aria-invalid', 'true');
  await expect(account).toHaveValue('invalid-uuid');

  await account.fill(replacement);
  await save.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Settings revision 4 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[2].body.requested.plane_automation_identity).toBe(replacement);
  await account.clear();
  await save.click();
  await expect(page.getByText('Settings revision 5 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[3].body.requested.plane_automation_identity).toBeNull();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('settings conflicts keep unsaved work until explicit reload confirmation', async ({
  page,
}) => {
  await fixture(page, { conflict: true });
  await open(page);
  await page
    .getByRole('textbox', { name: 'Agent instructions', exact: true })
    .fill('Keep this unsaved work');
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Your changes have been kept')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Agent instructions', exact: true })).toHaveValue(
    'Keep this unsaved work',
  );
  await page.getByRole('button', { name: 'Reload latest settings' }).click();
  await page.getByRole('button', { name: 'Keep editing' }).click();
  await expect(page.getByRole('textbox', { name: 'Agent instructions', exact: true })).toHaveValue(
    'Keep this unsaved work',
  );
  await page.getByRole('button', { name: 'Reload latest settings' }).click();
  await page.getByRole('button', { name: 'Discard edits and reload' }).click();
  await expect(page.getByRole('textbox', { name: 'Agent instructions', exact: true })).toHaveValue(
    'Saved instructions',
  );
});

for (const scenario of ['first save', 'saved settings', 'reload'] as const) {
  test(`concurrent remapping during ${scenario} requires a consistent snapshot before saving`, async ({
    page,
  }) => {
    const state = await fixture(page);
    const pending = await gate();
    const mappings = {
      plane_connection_id: id(301),
      plane_discovery_id: id(302),
      plane_workspace: 'workspace',
      plane_project_id: 'plane-project',
      github_connection_id: id(303),
      github_repository_id: '1001',
    };
    let aggregateRevision = 4;
    await page.route(api().replace(/\/settings$/, ''), (route) =>
      json(route, {
        project: { ...summary(), revision: aggregateRevision },
        mappings: { ...mappings },
        readiness_blockers: [],
      }),
    );
    if (scenario === 'reload') {
      await open(page);
      await page
        .getByRole('textbox', { name: 'Agent instructions', exact: true })
        .fill('Keep this unsaved work');
    }
    await page.route(api(), async (route) => {
      if (route.request().method() !== 'GET') return route.fallback();
      pending.started();
      await pending.wait;
      // Another editor remaps after the configuration read, before settings returns.
      aggregateRevision = 5;
      mappings.github_repository_id = '2002';
      await json(route, {
        revision: aggregateRevision,
        head:
          scenario === 'first save'
            ? null
            : { ...revision(3, aggregateRevision), mappings: { ...mappings } },
        defaults,
        initial: requested(),
      });
      pending.finished();
    });
    if (scenario === 'reload') {
      await page.getByRole('button', { name: 'Reload settings', exact: true }).click();
      await page.getByRole('button', { name: 'Discard edits and reload' }).click();
    } else await page.goto(url());
    await pending.began;
    pending.release();
    await pending.done;
    await expect(page.getByRole('button', { name: 'Reload latest settings' })).toBeEnabled();
    const save = page.getByRole('button', { name: 'Save settings revision' });
    if (scenario === 'reload') {
      await expect(save).toBeDisabled();
      await expect(
        page.getByRole('textbox', { name: 'Agent instructions', exact: true }),
      ).toHaveValue('Keep this unsaved work');
      await expect(page.getByText('GitHub repository 1001', { exact: false })).toBeVisible();
    } else await expect(save).toHaveCount(0);
    expect(state.mutations).toHaveLength(0);

    // An explicit reload now reads the same aggregate revision for both resources.
    await page.getByRole('button', { name: 'Reload latest settings' }).click();
    await page.getByRole('button', { name: 'Discard edits and reload' }).click();
    await expect(page.getByText('GitHub repository 2002', { exact: false })).toBeVisible();
    await expect(save).toBeEnabled();
    await save.focus();
    await page.keyboard.press('Enter');
    await expect.poll(() => state.mutations.length).toBe(1);
    expect(state.mutations[0].headers['if-match']).toBe('"rev-5"');
    expect(state.mutations[0].body.expected_settings_number).toBe(
      scenario === 'first save' ? null : 3,
    );
  });
}

test('bounds and reference stages have field feedback and never collect secret values', async ({
  page,
}) => {
  const state = await fixture(page);
  await open(page);
  await page.getByRole('combobox', { name: 'Project concurrency source' }).selectOption('override');
  await page.getByRole('spinbutton', { name: 'Project concurrency', exact: true }).fill('6');
  await expect(page.getByText('Use a whole number from 1 to 5.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toBeDisabled();
  await page.getByRole('spinbutton', { name: 'Project concurrency', exact: true }).fill('5');
  await page
    .getByRole('textbox', { name: 'Agent instructions', exact: true })
    .fill('é'.repeat(16385));
  await expect(page.getByText('Agent instructions must be at most 32 KiB in UTF-8.')).toBeVisible();
  await page.getByRole('textbox', { name: 'Agent instructions', exact: true }).fill('');
  await page.getByRole('button', { name: 'Add secret reference' }).click();
  await page
    .getByRole('combobox', { name: 'Approved grant for reference 1', exact: true })
    .selectOption(id(501));
  await expect(
    page.getByRole('combobox', { name: 'Pinned version for reference 1', exact: true }),
  ).toHaveValue(id(502));
  await page.getByRole('textbox', { name: 'Environment name 1', exact: true }).fill('TEST_TOKEN');
  await page
    .getByRole('combobox', { name: 'Validation access for reference 1', exact: true })
    .selectOption('selected');
  await expect(
    page.getByText(
      'Warning: repository code or Codex in Validation can read and exfiltrate this value.',
    ),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[0].body.requested.secrets).toEqual([
    {
      grant_id: id(501),
      version_id: id(502),
      environment_name: 'TEST_TOKEN',
      stages: ['validation'],
    },
  ]);
  expect(JSON.stringify(state.mutations[0].body)).not.toContain('plaintext');
});

test('configuration denial prevents settings reads and source controls', async ({ page }) => {
  const state = await fixture(page, { denied: true });
  await page.goto(url());
  await expect(page.getByText('Request could not be completed')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toHaveCount(0);
  expect(state.reads()).toBe(0);
});

test('administrator settings require a reason and send scoped headers on reads and save', async ({
  page,
}) => {
  const state = await fixture(page, { admin: true });
  await page.goto(url(org, project, true));
  await expect(page.getByRole('textbox', { name: 'Administrative reason' })).toBeVisible();
  expect(state.reads()).toBe(0);
  await page
    .getByRole('textbox', { name: 'Administrative reason' })
    .fill('Inspect settings after support request');
  await page.getByRole('button', { name: 'Open settings' }).click();
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toBeVisible();
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[0].path).toContain(
    `/admin/organizations/${org}/projects/${project}/settings`,
  );
  expect(state.mutations[0].headers['x-linex-admin-reason']).toBe(
    'Inspect settings after support request',
  );
  await expect(page.getByText('Settings administration is scoped', { exact: false })).toBeVisible();
});

for (const operation of ['read', 'history', 'save', 'csrf'] as const) {
  test(`delayed settings ${operation} cannot affect another organization`, async ({ page }) => {
    const state = await fixture(page);
    const pending = await gate();
    const lateAccount = '60000000-0000-4000-8000-000000000011';
    const lateSettings = { ...requested(), plane_automation_identity: lateAccount };
    if (operation === 'read' || operation === 'history') {
      await page.route(operation === 'read' ? api() : `${api()}/history*`, async (route) => {
        if (route.request().method() === 'OPTIONS') return json(route, null, 204);
        pending.started();
        await pending.wait;
        await json(
          route,
          operation === 'read'
            ? { revision: 4, head: revision(2, 4, lateSettings), defaults, initial: requested() }
            : { items: [revision(2, 4, lateSettings)], next_cursor: null },
        ).catch(() => undefined);
        pending.finished();
      });
      await page.goto(url());
      await pending.began;
    } else {
      await open(page);
      await page.route(
        operation === 'save' ? api() : `${manager}/api/v1/auth/csrf-token`,
        async (route) => {
          if (route.request().method() === 'OPTIONS') return json(route, null, 204);
          pending.started();
          await pending.wait;
          await json(
            route,
            operation === 'save' ? revision(3, 5, lateSettings) : { csrf_token: 'c'.repeat(43) },
          ).catch(() => undefined);
          pending.finished();
        },
      );
      await page
        .getByRole('textbox', { name: 'Plane automation account ID (optional)' })
        .fill(lateAccount);
      await page.getByRole('button', { name: 'Save settings revision' }).click();
      await pending.began;
    }
    await page.getByRole('combobox', { name: 'Organization', exact: true }).selectOption(beta);
    await expect(page).toHaveURL(new RegExp(`/organizations/${beta}/projects$`));
    await expect(page.getByText('Other tenant project', { exact: true })).toBeVisible();
    pending.release();
    await pending.done;
    await expect(page.getByText('Saved instructions', { exact: true })).toHaveCount(0);
    await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Save settings revision' })).toHaveCount(0);
    await expect(
      page.getByRole('textbox', { name: 'Plane automation account ID (optional)' }),
    ).toHaveCount(0);
    if (operation === 'csrf') expect(state.mutations).toHaveLength(0);
  });
}

test('a delayed settings read cannot repopulate a different project route', async ({ page }) => {
  await fixture(page);
  const pending = await gate();
  await page.route(api(), async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    pending.started();
    await pending.wait;
    await json(route, { revision: 4, head: revision(), defaults, initial: requested() }).catch(
      () => undefined,
    );
    pending.finished();
  });
  await page.goto(url());
  await pending.began;
  await page.getByRole('link', { name: 'Project configuration and mappings' }).click();
  await expect(page).toHaveURL(new RegExp(`/projects/${project}$`));
  await expect(page.getByRole('heading', { name: 'Settings project', exact: true })).toBeVisible();
  pending.release();
  await pending.done;
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Agent instructions', exact: true })).toHaveCount(
    0,
  );
});

test('safe script validation feedback identifies the field and keeps rejected source for correction', async ({
  page,
}) => {
  await fixture(page);
  await open(page);
  let attempts = 0;
  await page.route(api(), async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    attempts += 1;
    if (attempts === 1)
      return json(route, failure('validation_failed'), 422, {
        'X-Linex-Validation-Field': 'validation',
      });
    return json(route, revision(3, 5, route.request().postDataJSON().requested));
  });
  const script = page.getByRole('textbox', { name: 'Validation script', exact: true });
  await script.fill('if then');
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(script).toHaveValue('if then');
  await expect(script).toHaveAttribute('aria-invalid', 'true');
  await expect(
    page.getByText(
      'Check this script and its timeout. Bash syntax validation does not run submitted code.',
    ),
  ).toBeVisible();
  await script.fill('printf valid');
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toBeEnabled();
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
});

test('reloading settings clears rejected script validation and permits saving without edits', async ({
  page,
}) => {
  const state = await fixture(page);
  await open(page);
  let reject = true;
  await page.route(api(), async (route) => {
    if (route.request().method() !== 'PATCH' || !reject) return route.fallback();
    reject = false;
    return json(route, failure('validation_failed'), 422, {
      'X-Linex-Validation-Field': 'validation',
    });
  });
  const script = page.getByRole('textbox', { name: 'Validation script', exact: true });
  const save = page.getByRole('button', { name: 'Save settings revision' });
  await script.fill('if then');
  await save.click();
  await expect(script).toHaveAttribute('aria-invalid', 'true');
  await expect(save).toBeDisabled();
  await page.getByRole('button', { name: 'Reload settings', exact: true }).click();
  await page.getByRole('button', { name: 'Discard edits and reload' }).click();
  await expect(script).toHaveValue('pnpm test');
  await expect(script).toHaveAttribute('aria-invalid', 'false');
  await expect(save).toBeEnabled();
  await save.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations).toHaveLength(1);
  expect(state.mutations[0].body.requested.validation.body).toBe('pnpm test');
});

test('machine, requested model and timeout overrides are saved without capability claims', async ({
  page,
}) => {
  const state = await fixture(page);
  await open(page);
  await page
    .getByRole('combobox', { name: 'Machine source', exact: true })
    .selectOption('override');
  for (const [label, value] of [
    ['server type', 'type-test'],
    ['location', 'location-test'],
    ['image', 'image-test'],
    ['architecture', 'x86_64'],
  ])
    await page.getByRole('textbox', { name: `Machine ${label}`, exact: true }).fill(value);
  await page
    .getByRole('textbox', { name: 'Codex model (optional)', exact: true })
    .fill('requested/model-1');
  await page
    .getByRole('textbox', { name: 'Reasoning effort (optional)', exact: true })
    .fill('xhigh');
  await page
    .getByRole('combobox', { name: 'Bootstrap timeout seconds source', exact: true })
    .selectOption('override');
  await page
    .getByRole('spinbutton', { name: 'Bootstrap timeout seconds', exact: true })
    .fill('7200');
  await page
    .getByRole('combobox', { name: 'Merge method source', exact: true })
    .selectOption('override');
  await page.getByRole('combobox', { name: 'Merge method', exact: true }).selectOption('rebase');
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations[0].body.requested.machine).toEqual({
    mode: 'override',
    value: {
      server_type: 'type-test',
      location: 'location-test',
      image: 'image-test',
      architecture: 'x86_64',
    },
  });
  expect(state.mutations[0].body.requested.codex_model).toBe('requested/model-1');
  expect(state.mutations[0].body.requested.bootstrap.timeout_seconds).toEqual({
    mode: 'override',
    value: 7200,
  });
  expect(state.mutations[0].body.requested.merge_method).toEqual({
    mode: 'override',
    value: 'rebase',
  });
  await expect(
    page.getByText('Availability has not been checked.', { exact: false }),
  ).toBeVisible();
});

test('first save sends an explicit absent head and complete inherited configuration', async ({
  page,
}) => {
  await fixture(page);
  const initial = { ...requested(), agent_instructions: inherit() };
  let first: SettingsRevisionResponse | null = null;
  let submitted:
    { expected_settings_number: number | null; requested: ProjectSettingsDto } | undefined;
  await page.route(`${api()}/history*`, (route) =>
    json(route, { items: first ? [first] : [], next_cursor: null }),
  );
  await page.route(api(), async (route) => {
    if (route.request().method() === 'GET')
      return json(route, { revision: 4, head: first, defaults, initial });
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    submitted = route.request().postDataJSON();
    first = revision(1, 5, submitted?.requested);
    return json(route, first);
  });
  await open(page);
  await expect(page.getByText('Current settings: not yet saved', { exact: false })).toBeVisible();
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 1 saved.', { exact: false })).toBeVisible();
  expect(submitted?.expected_settings_number).toBeNull();
  expect(submitted?.requested.codex_model).toBeNull();
  expect(submitted?.requested.machine).toEqual({ mode: 'inherit' });
  expect(submitted?.requested.retention_days).toEqual({ mode: 'inherit' });
});

test('delayed settings save cannot show feedback on a different project route', async ({
  page,
}) => {
  await fixture(page);
  await open(page);
  const pending = await gate();
  await page.route(api(), async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    pending.started();
    await pending.wait;
    await json(route, revision(3, 5)).catch(() => undefined);
    pending.finished();
  });
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await pending.began;
  await page.getByRole('link', { name: 'Project configuration and mappings' }).click();
  await expect(page).toHaveURL(new RegExp(`/projects/${project}$`));
  await expect(page.getByRole('heading', { name: 'Settings project', exact: true })).toBeVisible();
  pending.release();
  await pending.done;
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Save settings revision' })).toHaveCount(0);
});

test('after save the inherited preview uses the server-captured defaults', async ({ page }) => {
  await fixture(page);
  await open(page);
  let updated = revision();
  await page.route(`${api()}/history*`, (route) =>
    json(route, { items: [updated], next_cursor: null }),
  );
  await page.route(api(), async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    const saved = revision(3, 5, route.request().postDataJSON().requested);
    saved.defaults = { ...defaults, retention_days: 14 };
    saved.effective = { ...saved.effective, retention_days: 14 };
    updated = saved;
    return json(route, saved);
  });
  await page.getByRole('button', { name: 'Save settings revision' }).click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  await expect(page.getByText('Inherited: 14 · Effective: 14', { exact: true })).toBeVisible();
  await expect(
    page.getByRole('combobox', { name: 'Artifact retention days source', exact: true }),
  ).toHaveValue('inherit');
});

test('secret references allow disjoint stages and reused grants while rejecting stage collisions and exact duplicates', async ({
  page,
}) => {
  const state = await fixture(page);
  await open(page);
  for (const reference of [
    { index: 1, grant: id(501), version: id(502), name: 'SHARED_TOKEN', stage: 'Bootstrap' },
    { index: 2, grant: id(503), version: id(504), name: 'SHARED_TOKEN', stage: 'Validation' },
    { index: 3, grant: id(501), version: id(502), name: 'OTHER_TOKEN', stage: 'Bootstrap' },
  ]) {
    await page.getByRole('button', { name: 'Add secret reference' }).click();
    await page
      .getByRole('combobox', {
        name: `Approved grant for reference ${reference.index}`,
        exact: true,
      })
      .selectOption(reference.grant);
    await expect(
      page.getByRole('combobox', {
        name: `Pinned version for reference ${reference.index}`,
        exact: true,
      }),
    ).toHaveValue(reference.version);
    await page
      .getByRole('textbox', { name: `Environment name ${reference.index}`, exact: true })
      .fill(reference.name);
    await page
      .getByRole('combobox', {
        name: `${reference.stage} access for reference ${reference.index}`,
        exact: true,
      })
      .selectOption('selected');
  }
  const save = page.getByRole('button', { name: 'Save settings revision' });
  const collision = page.getByText(
    'Duplicate references or conflicting environment bindings in the same stage are not allowed.',
    { exact: true },
  );
  await expect(save).toBeEnabled();
  await page
    .getByRole('combobox', { name: 'Bootstrap access for reference 2', exact: true })
    .selectOption('selected');
  await expect(collision).toBeVisible();
  await expect(save).toBeDisabled();
  expect(state.mutations).toHaveLength(0);
  await page
    .getByRole('combobox', { name: 'Bootstrap access for reference 2', exact: true })
    .selectOption('none');
  await expect(save).toBeEnabled();
  await page.getByRole('textbox', { name: 'Environment name 3', exact: true }).fill('SHARED_TOKEN');
  await expect(collision).toBeVisible();
  await expect(save).toBeDisabled();
  await page.getByRole('textbox', { name: 'Environment name 3', exact: true }).fill('OTHER_TOKEN');
  await expect(collision).toHaveCount(0);
  await expect(save).toBeEnabled();
  await save.click();
  await expect(page.getByText('Settings revision 3 saved.', { exact: false })).toBeVisible();
  expect(state.mutations).toHaveLength(1);
  expect(state.mutations[0].body.requested.secrets).toEqual([
    {
      grant_id: id(501),
      version_id: id(502),
      environment_name: 'SHARED_TOKEN',
      stages: ['bootstrap'],
    },
    {
      grant_id: id(503),
      version_id: id(504),
      environment_name: 'SHARED_TOKEN',
      stages: ['validation'],
    },
    {
      grant_id: id(501),
      version_id: id(502),
      environment_name: 'OTHER_TOKEN',
      stages: ['bootstrap'],
    },
  ]);
});
