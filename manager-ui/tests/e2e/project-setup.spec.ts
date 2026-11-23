import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';
const manager = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const ui = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const id = (n: number) => `01991e31-6b31-7000-8000-${n.toString().padStart(12, '0')}`;
const org = id(1),
  beta = id(2),
  project = id(101),
  timestamp = '2026-10-29T12:00:00Z';
const url = (admin = false) =>
  `/${admin ? 'admin/' : ''}organizations/${org}/projects/${project}/setup`;
const api = (admin = false) => `${manager}/api/v1${url(admin)}`;
const fail = (code = 'forbidden') => ({
  error: { code, message: 'Safe failure', request_id: id(9001) },
});
async function json(route: Route, body: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': ui,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, POST, PUT, PATCH, DELETE, OPTIONS',
      'access-control-allow-headers':
        'Content-Type, X-CSRF-Token, If-Match, Idempotency-Key, X-Linex-Admin-Reason',
    },
    body: status === 204 ? undefined : JSON.stringify(body),
  });
}
const membership = (selected: string, role = 'owner') => ({
  id: selected,
  display_name: selected === org ? 'Engineering' : 'Other organization',
  state: 'active',
  revision: 1,
  created_at: timestamp,
  updated_at: timestamp,
  suspended_at: null,
  membership_id: id(selected === org ? 10 : 11),
  role,
  membership_revision: 1,
  membership_created_at: timestamp,
});
const names = [
  'linex',
  'linex:running',
  'linex:needs-feedback',
  'linex:review',
  'linex:done',
  'linex:failed',
];
async function fixture(
  page: Page,
  options: {
    operator?: boolean;
    admin?: boolean;
    denied?: boolean;
    manual?: boolean;
    conflict?: boolean;
    running?: boolean;
    ingestionAvailable?: boolean;
  } = {},
) {
  let revision = 4;
  let secretNumber: number | null = null;
  const ingestionAvailable = options.ingestionAvailable ?? false;
  const mutations: {
    path: string;
    method: string;
    headers: Record<string, string>;
    body: unknown;
  }[] = [];
  const overview = () => ({
    github: {
      reference: 'main',
      commit: 'c'.repeat(40),
      archived: false,
      disabled: false,
      missing_permissions: [],
      ruleset_signatures_required: false,
      classic_signature_policy: 'unknown',
    },
    github_error: null,
    webhook: {
      revision,
      callback_url: `${manager}/webhooks/plane/${'a'.repeat(43)}`,
      secret_number: secretNumber,
      replaced_at: secretNumber ? timestamp : null,
      last_authenticated_at: null,
      ingestion_available: ingestionAvailable,
    },
    latest_operation: options.running ? operation('running') : null,
    observed_at: timestamp,
    observation_current: true,
    plane: {
      labels: names.map((name, n) => ({
        name,
        observed_ids: options.manual && n === 0 ? [] : [`label-${n}`],
      })),
      states: [
        { id: '20000000-0000-4000-8000-000000000001', name: 'Duplicate name', group: 'started' },
        { id: '20000000-0000-4000-8000-000000000002', name: 'Duplicate name', group: 'completed' },
      ],
      in_progress_valid: true,
      done_valid: true,
      manual_labels: options.manual ? ['linex'] : [],
      uncertain_labels: [],
    },
  });
  const operation = (state: string) => ({
    id: id(301),
    number: 1,
    state,
    created_at: timestamp,
    finished_at: state === 'succeeded' ? timestamp : null,
    retry_at: null,
    error_code: null,
  });
  await page.route(`${manager}/api/v1/**`, async (route) => {
    const request = route.request(),
      path = new URL(request.url()).pathname,
      method = request.method();
    if (method === 'OPTIONS') return json(route, null, 204);
    if (path === '/api/v1/me')
      return json(route, {
        id: id(9000),
        github_login: 'setup-user',
        display_name: 'Setup user',
        invitation_eligible: true,
        organization_access: 'available',
        platform_administrator: options.admin ?? false,
        verified_email_status: 'available',
      });
    if (path === '/api/v1/me/organizations')
      return json(route, {
        items: [membership(org, options.operator ? 'member' : 'owner'), membership(beta)],
        next_cursor: null,
      });
    if (path === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (/\/organizations\/[^/]+$/.test(path))
      return json(route, membership(path.endsWith(beta) ? beta : org));
    if (method === 'POST' || method === 'PUT')
      mutations.push({ path, method, headers: request.headers(), body: request.postDataJSON() });
    if (path.endsWith('/setup/webhook')) {
      if (options.denied) return json(route, fail(), 403);
      if (options.conflict) return json(route, fail('revision_conflict'), 412);
      revision += 1;
      secretNumber = (secretNumber ?? 0) + 1;
      return json(route, overview().webhook);
    }
    if (path.endsWith('/setup/operations')) return json(route, operation('running'), 202);
    if (path.includes('/setup/operations/'))
      return json(route, operation(options.running ? 'running' : 'succeeded'));
    if (path.endsWith('/setup'))
      return options.denied ? json(route, fail(), 403) : json(route, overview());
    if (path.endsWith('/provider-choices')) return json(route, { items: [], next_cursor: null });
    if (path.endsWith('/projects')) return json(route, { items: [], next_cursor: null });
    if (path.includes('/projects/'))
      return json(route, {
        project: {
          id: project,
          display_name: 'Setup project',
          state: 'draft',
          revision,
          created_at: timestamp,
          updated_at: timestamp,
        },
        mappings: {
          plane_connection_id: id(401),
          plane_discovery_id: id(402),
          plane_workspace: 'team',
          plane_project_id: '10000000-0000-4000-8000-000000000001',
          github_connection_id: id(403),
          github_repository_id: '9007199254740993',
        },
        readiness_blockers: [
          'codex_credential_pending',
          'machine_selection_pending',
          'secret_validation_pending',
          ...(ingestionAvailable ? [] : ['plane_ingestion_pending']),
        ],
      });
    return json(route, fail('not_found'), 404);
  });
  return { mutations, overview, operation };
}
async function open(page: Page) {
  await page.goto(url());
  await expect(page.getByRole('button', { name: 'Save webhook secret' })).toBeVisible();
}
function gate() {
  let release!: () => void, started!: () => void, finished!: () => void;
  const wait = new Promise<void>((r) => (release = r)),
    began = new Promise<void>((r) => (started = r));
  const done = new Promise<void>((resolve) => {
    finished = resolve;
  });
  return { release, started, finished, wait, began, done };
}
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

test('Owner setup provides exact manual labels, stable state IDs, write-only secret replacement and honest blockers', async ({
  page,
}) => {
  const state = await fixture(page, { manual: true });
  await open(page);
  await expect(page.getByText('Manual label creation required', { exact: true })).toBeVisible();
  await expect(page.getByText('Delivery verification only', { exact: true })).toBeVisible();
  await expect(page.getByText(/Work deliveries receive HTTP 503/)).toBeVisible();
  await expect(page.getByText(/Disable the Plane webhook after testing/)).toBeVisible();
  await page.getByText('Discovered states and stable IDs', { exact: true }).click();
  await expect(
    page.getByText('20000000-0000-4000-8000-000000000001', { exact: true }),
  ).toBeVisible();
  const input = page.getByLabel('One-time webhook secret');
  await input.fill('synthetic-browser-webhook-secret');
  await page.getByRole('button', { name: 'Save webhook secret' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByLabel('Replacement webhook secret')).toHaveValue('');
  await expect(
    page.getByText('Webhook secret replaced. Send a new signed delivery to verify this version.'),
  ).toBeVisible();
  expect(state.mutations[0].headers['if-match']).toBe('"rev-4"');
  expect(state.mutations[0].headers['x-csrf-token']).toBe('c'.repeat(43));
  expect(state.mutations[0].body).toEqual({ secret: 'synthetic-browser-webhook-secret' });
  expect(
    await page.evaluate(() =>
      JSON.stringify({ local: { ...localStorage }, session: { ...sessionStorage } }),
    ),
  ).not.toContain('synthetic-browser-webhook-secret');
  await expect(page.getByRole('button', { name: /Enable project/ })).toHaveCount(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
test('durable Plane ingestion replaces the 503 and disable guidance while scheduling stays blocked', async ({
  page,
}) => {
  await fixture(page, { ingestionAvailable: true });
  await open(page);
  await expect(page.getByText('Durable ingestion is available', { exact: true })).toBeVisible();
  await expect(page.getByText(/HTTP 200 confirms Linex stored the delivery/)).toBeVisible();
  await expect(page.getByText(/HTTP 503|Disable the Plane webhook/)).toHaveCount(0);
  await expect(page.getByText('Scheduling remains blocked', { exact: true })).toBeVisible();
  for (const blocker of [
    'codex credential pending',
    'machine selection pending',
    'secret validation pending',
  ]) {
    await expect(page.getByText(blocker, { exact: true })).toBeVisible();
  }
  await expect(page.getByText('plane ingestion pending', { exact: true })).toHaveCount(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});
test('Operators configure assigned projects without fetching shared organization credentials', async ({
  page,
}) => {
  const requested: string[] = [];
  page.on('request', (r) => requested.push(r.url()));
  await fixture(page, { operator: true });
  await open(page);
  await expect(
    page.getByRole('button', { name: 'Verify providers and reconcile labels' }),
  ).toBeEnabled();
  expect(
    requested.some((u) => u.includes('/connections/plane') || u.includes('/connections/github')),
  ).toBe(false);
});

test('a pending operation offers server-authorized recovery without clearing blockers', async ({
  page,
}) => {
  const state = await fixture(page, { running: true });
  await open(page);
  await page.getByRole('button', { name: 'Recover or continue verification' }).click();
  await expect
    .poll(() => state.mutations.filter((m) => m.path.endsWith('/setup/operations')).length)
    .toBe(1);
  expect(state.mutations[0].headers['if-match']).toBe('"rev-4"');
  await expect(page.getByText('Scheduling remains blocked', { exact: true })).toBeVisible();
});
test('administration requires a reason on reads, polls and mutations', async ({ page }) => {
  const state = await fixture(page, { admin: true });
  await page.goto(url(true));
  await page.getByLabel('Administrative reason').fill('Repair project setup');
  await page.getByRole('button', { name: 'Enter administration' }).click();
  await page.getByLabel('One-time webhook secret').fill('synthetic-admin-secret');
  await page.getByRole('button', { name: 'Save webhook secret' }).click();
  await expect(page.getByLabel('Replacement webhook secret')).toHaveValue('');
  expect(state.mutations[0].path).toContain('/admin/organizations/');
  expect(state.mutations[0].headers['x-linex-admin-reason']).toBe('Repair project setup');
});
test('permission denial exposes no callback or secret control', async ({ page }) => {
  await fixture(page, { denied: true });
  await page.goto(url());
  await expect(page.getByText('Request could not be completed')).toBeVisible();
  await expect(page.getByLabel('Project callback URL')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Save webhook secret' })).toHaveCount(0);
});
test('conflicting secret replacement preserves displayed precondition until deliberate refresh', async ({
  page,
}) => {
  const state = await fixture(page, { conflict: true });
  await open(page);
  await page.getByLabel('One-time webhook secret').fill('synthetic-conflict-secret');
  await page.getByRole('button', { name: 'Save webhook secret' }).click();
  await expect(page.getByText('Request could not be completed')).toBeVisible();
  await expect(page.getByLabel('One-time webhook secret')).toHaveValue('');
  expect(state.mutations[0].headers['if-match']).toBe('"rev-4"');
  await expect(page.getByText('Secret: not configured.', { exact: false })).toBeVisible();
  await page.getByRole('button', { name: 'Refresh setup status' }).click();
  await expect(page.getByText('Request could not be completed')).toHaveCount(0);
});
for (const destination of ['route', 'tenant'] as const) {
  for (const delayed of ['read', 'secret', 'csrf', 'start', 'poll'] as const) {
    test(`delayed ${delayed} cannot update or dispatch after a ${destination} change`, async ({
      page,
    }) => {
      const state = await fixture(page, { running: delayed === 'poll', ingestionAvailable: true });
      const blocked = gate();
      const target =
        delayed === 'csrf'
          ? `${manager}/api/v1/auth/csrf-token`
          : delayed === 'read'
            ? api()
            : delayed === 'secret'
              ? `${api()}/webhook`
              : delayed === 'start'
                ? `${api()}/operations`
                : `${api()}/operations/${id(301)}`;
      await page.route(target, async (route) => {
        if (route.request().method() === 'OPTIONS') return route.fallback();
        blocked.started();
        await blocked.wait;
        try {
          if (delayed === 'csrf') await json(route, { csrf_token: 'c'.repeat(43) });
          else
            await json(
              route,
              delayed === 'secret'
                ? state.overview().webhook
                : delayed === 'start' || delayed === 'poll'
                  ? state.operation('succeeded')
                  : state.overview(),
            );
        } finally {
          blocked.finished();
        }
      });
      await page.goto(url());
      if (delayed === 'secret' || delayed === 'csrf') {
        await expect(page.getByLabel('One-time webhook secret')).toBeVisible();
        await page.getByLabel('One-time webhook secret').fill('synthetic-delayed-secret');
        await page.getByRole('button', { name: 'Save webhook secret' }).click();
      }
      if (delayed === 'start')
        await page.getByRole('button', { name: 'Verify providers and reconcile labels' }).click();
      await blocked.began;
      if (destination === 'route') {
        await page.getByRole('link', { name: 'Project configuration', exact: true }).click();
        await expect(page).toHaveURL(new RegExp(`/projects/${project}$`));
      } else {
        await page.getByLabel('Organization', { exact: true }).selectOption(beta);
        await expect(page).toHaveURL(new RegExp(`/organizations/${beta}/projects$`));
      }
      blocked.release();
      await blocked.done;
      await expect(
        page.getByRole('heading', {
          name: destination === 'route' ? 'Setup project' : 'Projects',
          exact: true,
        }),
      ).toBeVisible();
      await expect(
        page.getByText(
          'Webhook secret replaced. Send a new signed delivery to verify this version.',
        ),
      ).toHaveCount(0);
      await expect(page.getByRole('heading', { name: 'Project setup', exact: true })).toHaveCount(
        0,
      );
      await expect(page.getByText('Durable ingestion is available', { exact: true })).toHaveCount(
        0,
      );
      if (delayed === 'csrf') expect(state.mutations).toEqual([]);
    });
  }
}
