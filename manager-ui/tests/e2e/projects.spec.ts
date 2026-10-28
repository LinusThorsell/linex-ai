import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';
const manager = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const ui = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const id = (n: number) => `01991e31-6b31-7000-8000-${n.toString().padStart(12, '0')}`;
const org = id(1),
  beta = id(2),
  projectId = id(101),
  connection = id(201),
  gitConnection = id(202);
const external = '10000000-0000-4000-8000-000000000001';
const timestamp = '2026-10-28T12:00:00Z';
const url = (organization = org, project?: string, admin = false) =>
  `/${admin ? 'admin/' : ''}organizations/${organization}/projects${project ? `/${project}` : ''}`;
const api = (organization = org, project?: string, admin = false) =>
  `${manager}/api/v1${url(organization, project, admin)}`;
const summary = (
  project = projectId,
  name = 'Duplicate project',
  state = 'draft',
  revision = 1,
) => ({
  id: project,
  display_name: name,
  state,
  revision,
  created_at: timestamp,
  updated_at: timestamp,
});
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
const plane = (number = 1) => ({
  connection_id: connection,
  connection_name: 'Duplicate connection',
  external_id: number === 1 ? external : '10000000-0000-4000-8000-000000000002',
  display_name: 'Duplicate Plane project',
  plane_discovery_id: id(301),
  plane_workspace: 'team',
});
const github = (number = 1) => ({
  connection_id: gitConnection,
  connection_name: 'Duplicate connection',
  external_id: number === 1 ? '9007199254740993' : '9007199254740994',
  display_name: 'example/duplicate',
  plane_discovery_id: null,
  plane_workspace: null,
});
const blockers = [
  'provider_mappings_missing',
  'settings_validation_pending',
  'plane_setup_pending',
  'codex_credential_pending',
  'machine_selection_pending',
  'secret_validation_pending',
];
async function json(route: Route, body: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': ui,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, POST, PATCH, DELETE, OPTIONS',
      'access-control-allow-headers':
        'Content-Type, X-CSRF-Token, Idempotency-Key, If-Match, X-Linex-Admin-Reason',
    },
    body: status === 204 ? undefined : JSON.stringify(body),
  });
}
function failure(code = 'forbidden') {
  return { error: { code, message: 'Safe failure', request_id: id(9001) } };
}
type Fixture = {
  role?: string;
  admin?: boolean;
  viewer?: boolean;
  rows?: ReturnType<typeof summary>[];
  mappings?: Record<string, string>;
  state?: string;
  githubUnavailable?: boolean;
};
async function fixture(page: Page, options: Fixture = {}) {
  let project = summary(projectId, 'Duplicate project', options.state);
  let mappings: unknown = options.mappings ?? null;
  let removed = false;
  let rows = options.rows ?? [summary(), summary(id(102))];
  const mutations: { method: string; body: unknown; headers: Record<string, string> }[] = [];
  await page.route(`${manager}/api/v1/**`, async (route) => {
    const request = route.request(),
      method = request.method(),
      parsed = new URL(request.url()),
      path = parsed.pathname;
    if (method === 'OPTIONS') return json(route, null, 204);
    if (path === '/api/v1/me')
      return json(route, {
        id: id(9000),
        github_login: 'project-user',
        display_name: 'Project user',
        invitation_eligible: true,
        organization_access: 'available',
        platform_administrator: options.admin ?? false,
        verified_email_status: 'available',
      });
    if (path === '/api/v1/me/organizations')
      return json(route, {
        items: [membership(org, options.role), membership(beta, options.role)],
        next_cursor: null,
      });
    if (path === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (
      [
        `/api/v1/organizations/${org}`,
        `/api/v1/organizations/${beta}`,
        `/api/v1/admin/organizations/${org}`,
        `/api/v1/admin/organizations/${beta}`,
      ].includes(path)
    )
      return json(route, membership(path.endsWith(org) ? org : beta, options.role));
    const belongsToBeta = path.includes(beta);
    if (path.endsWith('/projects') && method === 'GET')
      return json(route, {
        items: belongsToBeta ? [summary(id(501), 'Other tenant project')] : removed ? [] : rows,
        next_cursor: null,
      });
    if (path.endsWith('/provider-choices'))
      return json(route, {
        items:
          parsed.searchParams.get('provider') === 'plane'
            ? [plane(), plane(2)]
            : options.githubUnavailable
              ? []
              : [github(), github(2)],
        next_cursor: null,
      });
    if (method !== 'GET')
      mutations.push({
        method,
        body: request.postData() ? request.postDataJSON() : null,
        headers: request.headers(),
      });
    if (path.endsWith('/projects') && method === 'POST') {
      const body = request.postDataJSON() as { display_name: string };
      const created = summary(id(199), body.display_name);
      rows = [...rows, created];
      return json(route, created, 201);
    }
    if (path.endsWith('/recovery'))
      return json(route, {
        id: project.id,
        display_name: project.display_name,
        revision: project.revision,
        deleted_at: timestamp,
        recovery_deadline: '2026-11-04T12:00:00Z',
      });
    if (path.endsWith('/restore')) {
      removed = false;
      project = { ...project, state: 'disabled', revision: project.revision + 1 };
      return json(route, project);
    }
    if (path.endsWith('/state')) {
      project = { ...project, state: 'disabled', revision: project.revision + 1 };
      return json(route, project);
    }
    if (path.endsWith(`/${projectId}`)) {
      if (method === 'PATCH') {
        const body = request.postDataJSON();
        mappings = body.mappings;
        project = { ...project, display_name: body.display_name, revision: project.revision + 1 };
        return json(route, { project, mappings, readiness_blockers: blockers.slice(1) });
      }
      if (method === 'DELETE') {
        removed = true;
        project = { ...project, revision: project.revision + 1 };
        return json(route, {
          id: project.id,
          display_name: project.display_name,
          revision: project.revision,
          deleted_at: timestamp,
          recovery_deadline: '2026-11-04T12:00:00Z',
        });
      }
      if (path === `/api/v1/projects/${projectId}`)
        return json(route, {
          id: project.id,
          display_name: project.display_name,
          state: project.state,
          revision: project.revision,
          created_at: timestamp,
        });
      if (removed) return json(route, failure('not_found'), 404);
      if (options.viewer) return json(route, failure(), 403);
      return json(route, { project, mappings, readiness_blockers: blockers });
    }
    return json(route, failure('not_found'), 404);
  });
  return { mutations };
}
async function detail(page: Page) {
  await page.goto(url(org, projectId));
  await expect(page.getByRole('button', { name: 'Save project', exact: true })).toBeVisible();
}
async function settled(page: Page) {
  await page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );
}
async function releaseResponse(page: Page, release: () => void, target: string, method = 'GET') {
  const response = page.waitForResponse(
    (value) => value.url().startsWith(target) && value.request().method() === method,
  );
  release();
  await (await response).finished();
  await settled(page);
}

// HTTP mocks isolate browser behavior; real sessions, RLS, mapping concurrency and
// audit/recovery semantics are separately exercised by the PostgreSQL harness.
test('Owner configures exact provider selections and deletes/restores with keyboard and accessible confirmation', async ({
  page,
}) => {
  const state = await fixture(page);
  await detail(page);
  const planeSelect = page.getByLabel('Plane project', { exact: true });
  await expect(planeSelect.locator('option')).toContainText([
    `Duplicate Plane project · ${external}`,
    '10000000-0000-4000-8000-000000000002',
  ]);
  await planeSelect.focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await planeSelect.selectOption(`${connection}/${external}`);
  await page
    .getByLabel('GitHub repository', { exact: true })
    .selectOption(`${gitConnection}/9007199254740993`);
  await page.getByRole('button', { name: 'Save project', exact: true }).click();
  await expect(page.getByText('Project configuration saved.')).toBeVisible();
  const saved = state.mutations.find((item) => item.method === 'PATCH')!;
  expect(saved.headers['if-match']).toBe('"rev-1"');
  expect(saved.headers['x-csrf-token']).toBeTruthy();
  expect(saved.body).toMatchObject({
    mappings: {
      plane_connection_id: connection,
      plane_discovery_id: id(301),
      plane_workspace: 'team',
      plane_project_id: external,
      github_connection_id: gitConnection,
      github_repository_id: '9007199254740993',
    },
  });
  await expect(page.getByRole('button', { name: 'Enable project', exact: true })).toBeDisabled();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Disable project', exact: true }).click();
  await expect(page.getByRole('alertdialog')).toContainText('Active work may finish');
  await page.getByRole('button', { name: 'Confirm disable', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(
    page.getByText('Project disabled. Queued work is canceled; active work may finish.'),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Delete project', exact: true }).click();
  await expect(page.getByRole('alertdialog')).toContainText('seven days');
  await expect(page.getByRole('button', { name: 'Confirm project deletion' })).toBeDisabled();
  await page.getByLabel('Type Duplicate project to confirm').fill('duplicate project');
  await expect(page.getByRole('button', { name: 'Confirm project deletion' })).toBeDisabled();
  await page.getByLabel('Type Duplicate project to confirm').fill('Duplicate project');
  const confirmation = page.getByRole('button', { name: 'Confirm project deletion' });
  await expect(confirmation).toBeEnabled();
  await confirmation.evaluate(async (element) => {
    await Promise.all(element.getAnimations().map((animation) => animation.finished));
  });
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Confirm project deletion' }).focus();
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(`${url(org, projectId)}?recover=1`);
  await expect(page.getByRole('button', { name: 'Restore disabled project' })).toBeVisible();
  await expect(
    page.getByText('Canceled work and revoked grants stay revoked.', { exact: false }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Restore disabled project' }).click();
  await expect(page).toHaveURL(url(org, projectId));
  await expect(page.getByRole('button', { name: 'Save project', exact: true })).toBeVisible();
  await page.setViewportSize({ width: 320, height: 740 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
});

for (const lifecycle of ['draft', 'disabled']) {
  test(
    'Name edit preserves saved discovery with newer Plane choices and unavailable GitHub in ' +
      lifecycle,
    async ({ page }) => {
      const mappings = {
        plane_connection_id: connection,
        plane_discovery_id: id(300),
        plane_workspace: 'team',
        plane_project_id: external,
        github_connection_id: gitConnection,
        github_repository_id: '9007199254740993',
      };
      const state = await fixture(page, { mappings, state: lifecycle, githubUnavailable: true });
      await detail(page);
      await page.getByLabel('Project name', { exact: true }).fill('Renamed project');
      await page.getByRole('button', { name: 'Save project', exact: true }).click();
      await expect(page.getByText('Project configuration saved.')).toBeVisible();
      expect(state.mutations.find((item) => item.method === 'PATCH')?.body).toEqual({
        display_name: 'Renamed project',
        mappings,
      });
    },
  );
}

test('Creation reloads an incomplete keyset page and preserves a separate link to the created project', async ({
  page,
}) => {
  await fixture(page);
  let lists = 0;
  await page.route(`${api()}?*`, async (route) => {
    lists += 1;
    return json(route, { items: [summary()], next_cursor: 'opaque-next-page' });
  });
  await page.goto(url());
  await expect(page.getByRole('heading', { name: 'Create a project', exact: true })).toBeVisible();
  await page.getByLabel('Project name', { exact: true }).fill('New project');
  await page.getByRole('button', { name: 'Create project', exact: true }).click();
  await expect(
    page.getByRole('link', { name: `Open New project · ${id(199)}`, exact: true }),
  ).toBeVisible();
  expect(lists).toBe(2);
  await expect(page.locator('tbody tr')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Load more projects' })).toBeVisible();
});

test('Viewer reads operational metadata and cannot create, configure, delete or recover', async ({
  page,
}) => {
  await fixture(page, { role: 'member', viewer: true });
  await page.goto(url(org, projectId));
  await expect(page.getByRole('heading', { name: 'Project status', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Save project', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Delete project', exact: true })).toHaveCount(0);
  await page.goto(url());
  await expect(
    page.getByRole('heading', { name: 'Projects you can access', exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Create a project', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Inspect recovery' })).toHaveCount(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('Admin uses explicit scoped routes and a reason on every protected request', async ({
  page,
}) => {
  await fixture(page, { admin: true });
  const protectedRequests: string[] = [];
  page.on('request', (request) => {
    if (
      request.method() !== 'OPTIONS' &&
      request.url().includes(`/api/v1/admin/organizations/${org}`)
    ) {
      protectedRequests.push(request.url());
      expect(request.headers()['x-linex-admin-reason']).toBe('Support recovery');
    }
  });
  await page.goto(url(org, projectId, true));
  await expect(page.getByLabel('Administrative reason')).toBeVisible();
  expect(protectedRequests).toHaveLength(0);
  await page.getByLabel('Administrative reason').fill('Support recovery');
  await page.getByRole('button', { name: 'Open projects', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Save project', exact: true })).toBeVisible();
  await expect(page.getByRole('status', { name: 'Platform administrator context' })).toBeVisible();
  await page.getByRole('button', { name: 'Save project', exact: true }).click();
  await expect(page.getByText('Project configuration saved.')).toBeVisible();
  expect(protectedRequests.length).toBeGreaterThanOrEqual(5);
});

test('Stale revision feedback offers a fresh reload and revoked configuration clears loaded selections', async ({
  page,
}) => {
  await fixture(page);
  let denied = false;
  await page.route(api(org, projectId), async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    if (route.request().method() === 'PATCH') {
      denied = true;
      return json(route, failure('revision_conflict'), 412);
    }
    if (denied) return json(route, failure(), 403);
    return route.fallback();
  });
  await detail(page);
  await page.getByRole('button', { name: 'Save project', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Refresh', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Project status', exact: true })).toBeVisible();
  await expect(page.getByLabel('Plane project', { exact: true })).toHaveCount(0);
});

for (const phase of ['list', 'configuration', 'choices'] as const) {
  test(`Delayed ${phase} read cannot replace the switched organization's projects`, async ({
    page,
  }) => {
    await fixture(page);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    let entered = false;
    const target =
      phase === 'list'
        ? `${api()}?*`
        : phase === 'configuration'
          ? api(org, projectId)
          : `${api(org, projectId)}/provider-choices?*`;
    await page.route(target, async (route) => {
      if (route.request().method() === 'OPTIONS') return json(route, null, 204);
      entered = true;
      await gate;
      return json(
        route,
        phase === 'list'
          ? { items: [summary(projectId, 'Private old project')], next_cursor: null }
          : phase === 'configuration'
            ? {
                project: summary(projectId, 'Private old project'),
                mappings: null,
                readiness_blockers: blockers,
              }
            : { items: [plane()], next_cursor: null },
      );
    });
    await page.goto(phase === 'list' ? url() : url(org, projectId));
    await expect.poll(() => entered).toBe(true);
    await page.getByLabel('Organization', { exact: true }).selectOption(beta);
    await expect(page.getByText('Other tenant project', { exact: true })).toBeVisible();
    await releaseResponse(page, release, target.replace('?*', ''));
    await expect(page).toHaveURL(url(beta));
    await expect(page.getByText('Private old project', { exact: true })).toHaveCount(0);
  });
}
for (const mutation of ['create', 'save'] as const) {
  test(`Delayed ${mutation} success cannot change or navigate a switched tenant`, async ({
    page,
  }) => {
    await fixture(page);
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    let entered = false;
    const target = mutation === 'create' ? api() : api(org, projectId);
    await page.route(target, async (route) => {
      const method = route.request().method();
      if (method === 'OPTIONS') return json(route, null, 204);
      if (method !== (mutation === 'create' ? 'POST' : 'PATCH')) return route.fallback();
      entered = true;
      await gate;
      return json(
        route,
        mutation === 'create'
          ? summary(id(199), 'Private created project')
          : {
              project: summary(projectId, 'Private saved project', 'draft', 2),
              mappings: null,
              readiness_blockers: blockers,
            },
        mutation === 'create' ? 201 : 200,
      );
    });
    await page.goto(mutation === 'create' ? url() : url(org, projectId));
    if (mutation === 'create') {
      await page.getByLabel('Project name', { exact: true }).fill('Private created project');
      await page.getByRole('button', { name: 'Create project', exact: true }).click();
    } else await page.getByRole('button', { name: 'Save project', exact: true }).click();
    await expect.poll(() => entered).toBe(true);
    await page.getByLabel('Organization', { exact: true }).selectOption(beta);
    await expect(page.getByText('Other tenant project', { exact: true })).toBeVisible();
    await releaseResponse(page, release, target, mutation === 'create' ? 'POST' : 'PATCH');
    await expect(page).toHaveURL(url(beta));
    await expect(page.getByText(/Private (created|saved) project/)).toHaveCount(0);
    await expect(page.getByText('Project configuration saved.')).toHaveCount(0);
  });
}

test('A delayed CSRF response cannot send an old-organization create request', async ({ page }) => {
  const state = await fixture(page);
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  let entered = false;
  await page.route(`${manager}/api/v1/auth/csrf-token`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    entered = true;
    await gate;
    return json(route, { csrf_token: 'c'.repeat(43) });
  });
  await page.goto(url());
  await page.getByLabel('Project name', { exact: true }).fill('Private unsent project');
  await page.getByRole('button', { name: 'Create project', exact: true }).click();
  await expect.poll(() => entered).toBe(true);
  await page.getByLabel('Organization', { exact: true }).selectOption(beta);
  await expect(page.getByText('Other tenant project', { exact: true })).toBeVisible();
  await releaseResponse(page, release, `${manager}/api/v1/auth/csrf-token`);
  expect(state.mutations.filter((item) => item.method === 'POST')).toHaveLength(0);
  await expect(page).toHaveURL(url(beta));
});

test('A delayed deletion response cannot navigate back after a route switch', async ({ page }) => {
  await fixture(page);
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  let entered = false;
  await page.route(api(org, projectId), async (route) => {
    if (route.request().method() !== 'DELETE') return route.fallback();
    entered = true;
    await gate;
    return json(route, {
      id: projectId,
      display_name: 'Duplicate project',
      revision: 2,
      deleted_at: timestamp,
      recovery_deadline: '2026-11-04T12:00:00Z',
    });
  });
  await page.goto(url());
  await page
    .getByRole('link', { name: `Open Duplicate project · ${projectId}`, exact: true })
    .click();
  await page.getByRole('button', { name: 'Delete project', exact: true }).click();
  await page.getByLabel('Type Duplicate project to confirm').fill('Duplicate project');
  await page.getByRole('button', { name: 'Confirm project deletion' }).click();
  await expect.poll(() => entered).toBe(true);
  await page.goBack();
  await expect(
    page.getByRole('heading', { name: 'Projects you can access', exact: true }),
  ).toBeVisible();
  await releaseResponse(page, release, api(org, projectId), 'DELETE');
  await expect(page).toHaveURL(url());
  await expect(page.getByRole('heading', { name: 'Recover project', exact: true })).toHaveCount(0);
});
