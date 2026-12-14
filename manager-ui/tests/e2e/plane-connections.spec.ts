import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';

const managerUrl = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const uiUrl = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const timestamp = '2026-10-23T12:00:00Z';
const syntheticKey = 'synthetic-plane-browser-key-canary';
const id = (index: number) => `01991e31-6b31-7000-8000-${index.toString().padStart(12, '0')}`;
const organizationId = id(1);
const otherOrganizationId = id(2);
const connectionId = id(101);
const otherConnectionId = id(102);

function connection(connection = connectionId) {
  return {
    id: connection,
    display_name: 'Shared Plane',
    workspace_slug: 'my-team',
    revision: 1,
    created_at: timestamp,
    removed_at: null,
    health: 'unchecked',
    checked_at: null,
    retry_at: null,
  };
}

function membership(organization: string, role = 'owner') {
  return {
    id: organization,
    display_name: organization === organizationId ? 'Engineering' : 'Other organization',
    state: 'active',
    revision: 1,
    created_at: timestamp,
    updated_at: timestamp,
    suspended_at: null,
    membership_id: id(organization === organizationId ? 10 : 11),
    role,
    membership_revision: 1,
    membership_created_at: timestamp,
  };
}

async function json(route: Route, body: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': uiUrl,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, POST, DELETE, OPTIONS',
      'access-control-allow-headers': 'Content-Type, X-CSRF-Token, Idempotency-Key, If-Match',
    },
    body: status === 204 ? undefined : JSON.stringify(body),
  });
}

async function common(page: Page, role = 'owner') {
  await page.route(`${managerUrl}/api/v1/**`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/api/v1/me') {
      return json(route, {
        id: id(9000),
        github_login: 'plane-owner',
        display_name: 'Plane Owner',
        verified_email_status: 'available',
        invitation_eligible: true,
        organization_access: 'available',
        platform_administrator: false,
      });
    }
    if (pathname === '/api/v1/me/organizations') {
      return json(route, {
        items: [membership(organizationId, role), membership(otherOrganizationId, role)],
        next_cursor: null,
      });
    }
    if (pathname === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (route.request().method() === 'GET' && pathname.endsWith('/connections/github'))
      return json(route, { items: [], next_cursor: null, authorization_available: true });
    return json(
      route,
      {
        error: { code: 'not_found', message: 'Unavailable', request_id: id(8000) },
      },
      404,
    );
  });
}

const routePath = (organization = organizationId) =>
  `/organizations/${organization}/connections/plane`;
const apiPath = (organization = organizationId) =>
  `${managerUrl}/api/v1/organizations/${organization}/connections/plane`;

test('Owner adds, inspects, tests, discovers and removes through the keyboard without key readback', async ({
  page,
}) => {
  await common(page);
  let rows = [connection(), connection(otherConnectionId)];
  let checked = false;
  let operationKind = 'test';
  let createCount = 0;
  let removeCount = 0;
  const consoleMessages: string[] = [];
  page.on('console', (message) => consoleMessages.push(message.text()));

  function operation(state: string) {
    return {
      id: id(201),
      connection_id: connectionId,
      kind: operationKind,
      state,
      health: state === 'succeeded' ? 'healthy' : 'unchecked',
      created_at: timestamp,
      finished_at: state === 'succeeded' ? timestamp : null,
      retry_at: null,
      workspace_slug: 'my-team',
      projects:
        operationKind === 'discover' && state === 'succeeded'
          ? [
              { id: '550e8400-e29b-41d4-a716-446655440001', name: 'Duplicate project' },
              { id: '550e8400-e29b-41d4-a716-446655440002', name: 'Duplicate project' },
            ]
          : [],
      complete: state === 'succeeded' && operationKind === 'discover',
    };
  }

  await page.route(`${apiPath()}/**`, async (route) => {
    const request = route.request();
    if (request.method() === 'OPTIONS') return json(route, undefined, 204);
    if (request.url().endsWith(`/operations/${id(201)}`)) {
      checked = true;
      return json(route, operation('succeeded'));
    }
    if (request.method() === 'POST') {
      expect(request.headers()['x-csrf-token']).toBe('c'.repeat(43));
      expect(request.headers()['idempotency-key']).toBeTruthy();
      expect(request.headers()['if-match']).toBe('"rev-1"');
      operationKind = request.postDataJSON().kind;
      return json(route, operation('pending'), 202);
    }
    if (request.method() === 'DELETE') {
      expect(request.headers()['content-type']).toBe('application/json');
      expect(request.headers()['x-csrf-token']).toBeTruthy();
      expect(request.headers()['if-match']).toBe('"rev-1"');
      rows = rows.filter((item) => item.id !== connectionId);
      removeCount += 1;
      return json(route, undefined, 204);
    }
    return json(route, {
      ...connection(),
      health: checked ? 'healthy' : 'unchecked',
      checked_at: checked ? timestamp : null,
    });
  });
  await page.route(`${apiPath()}*`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({
        display_name: 'Shared Plane',
        workspace_slug: 'my-team',
        api_key: syntheticKey,
      });
      expect(route.request().headers()['x-csrf-token']).toBeTruthy();
      expect(route.request().headers()['idempotency-key']).toBeTruthy();
      createCount += 1;
      return json(route, connection(id(103)), 201);
    }
    return json(route, { items: rows, next_cursor: null });
  });

  await page.goto(routePath());
  await expect(page.getByRole('heading', { name: 'Plane connections', exact: true })).toBeVisible();
  await expect(page.getByLabel('Connection name')).toBeEnabled();
  await page.getByLabel('Connection name').focus();
  await page.keyboard.type('Shared Plane');
  await page.keyboard.press('Tab');
  await page.keyboard.type('my-team');
  await page.keyboard.press('Tab');
  await page.keyboard.type(syntheticKey);
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(
    page.getByText('Plane connection added. Test it to confirm workspace access.'),
  ).toBeVisible();
  await expect(page.getByLabel('Plane API key')).toHaveValue('');
  expect(createCount).toBe(1);

  const choice = page.getByLabel('Inspect connection');
  await expect(choice.getByRole('option')).toHaveText([
    'Choose a connection',
    'Shared Plane · 00000101',
    'Shared Plane · 00000102',
  ]);
  await choice.focus();
  await page.keyboard.press('ArrowDown');
  await expect(
    page.getByRole('heading', { name: 'Shared Plane · 00000101', exact: true }),
  ).toBeVisible();
  await page.getByRole('button', { name: 'Test connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Connection test completed.', { exact: true })).toBeVisible();
  await expect(page.getByText('Access confirmed', { exact: true }).first()).toBeVisible();
  await page.getByRole('button', { name: 'Discover projects', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(
    page.getByText('Workspace discovery completed: 2 accessible projects.'),
  ).toBeVisible();
  await page.getByLabel('Accessible project').focus();
  await page.keyboard.press('ArrowDown');
  await expect(
    page.getByText(/Selected project resource: 550e8400-e29b-41d4-a716-446655440001/),
  ).toBeVisible();
  await expect(page.getByLabel('Accessible project').getByRole('option')).toHaveText([
    'Choose a project to inspect',
    'Duplicate project · 550e8400-e29b-41d4-a716-446655440001',
    'Duplicate project · 550e8400-e29b-41d4-a716-446655440002',
  ]);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Remove connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toBeVisible();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Remove Plane connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Plane connection removed. New use has stopped.')).toBeVisible();
  await expect(page.getByLabel('Inspect connection')).toBeFocused();
  expect(removeCount).toBe(1);
  expect(await page.locator('body').innerText()).not.toContain(syntheticKey);
  expect(consoleMessages.join('\n')).not.toContain(syntheticKey);
  const stored = await page.evaluate(() =>
    JSON.stringify({ local: { ...localStorage }, session: { ...sessionStorage } }),
  );
  expect(stored).not.toContain(syntheticKey);
});

test('Members receive no shared connection controls or organization health query', async ({
  page,
}) => {
  await common(page, 'member');
  let requests = 0;
  await page.route(`${apiPath()}*`, async (route) => {
    requests += 1;
    await json(
      route,
      { error: { code: 'forbidden', message: 'Denied', request_id: id(8000) } },
      403,
    );
  });
  await page.goto(routePath());
  await expect(page.getByRole('heading', { name: 'Owner access required' })).toBeVisible();
  await expect(page.getByLabel('Plane API key')).toHaveCount(0);
  await expect(page.getByLabel('Inspect connection')).toHaveCount(0);
  expect(requests).toBe(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('Server authorization failures use safe request-ID feedback', async ({ page }) => {
  await common(page);
  await page.route(`${apiPath()}*`, async (route) => {
    await json(
      route,
      { error: { code: 'forbidden', message: syntheticKey, request_id: id(8000) } },
      403,
    );
  });
  await page.goto(routePath());
  await expect(page.getByRole('alert')).toContainText(
    'You do not have permission to perform this action.',
  );
  await expect(page.getByRole('alert')).toContainText(id(8000));
  await expect(page.locator('body')).not.toContainText(syntheticKey);
});

test('Creation reloads the first incomplete keyset page before loading later connections', async ({
  page,
}) => {
  await common(page);
  let created = false;
  let firstPageReads = 0;
  await page.route(`${apiPath()}*`, async (route) => {
    const request = route.request();
    if (request.method() === 'OPTIONS') return json(route, undefined, 204);
    if (request.method() === 'POST') {
      created = true;
      return json(route, connection(id(103)), 201);
    }
    const cursor = new URL(request.url()).searchParams.get('cursor');
    if (cursor)
      return json(route, {
        items: [connection(otherConnectionId), connection(id(103))],
        next_cursor: null,
      });
    firstPageReads += 1;
    return json(route, { items: [connection()], next_cursor: 'bounded-next-page' });
  });
  await page.goto(routePath());
  await page.getByLabel('Connection name').fill('Shared Plane');
  await page.getByLabel('Workspace slug', { exact: true }).fill('my-team');
  await page.getByLabel('Plane API key').fill(syntheticKey);
  await page.getByRole('button', { name: 'Add connection', exact: true }).click();
  await expect(page.getByText(/Plane connection added/)).toBeVisible();
  expect(created).toBe(true);
  expect(firstPageReads).toBe(2);
  await expect(page.getByLabel('Inspect connection').getByRole('option')).toHaveCount(2);
  await page.getByRole('button', { name: 'Load more connections' }).click();
  await expect(page.getByLabel('Inspect connection').getByRole('option')).toHaveCount(4);
});

for (const delayed of ['read', 'mutation', 'operation'] as const) {
  test(`Delayed ${delayed} cannot restore previous organization data or feedback`, async ({
    page,
  }) => {
    await common(page);
    let release: (() => void) | undefined;
    let entered: (() => void) | undefined;
    const waiting = new Promise<void>((resolve) => {
      entered = resolve;
    });
    const delayedResponse = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route(`${apiPath(otherOrganizationId)}*`, (route) =>
      json(route, {
        items: [{ ...connection(id(104)), display_name: 'Other tenant connection' }],
        next_cursor: null,
      }),
    );
    await page.route(`${apiPath()}/**`, async (route) => {
      if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
      if (route.request().method() === 'POST') {
        entered?.();
        await delayedResponse;
        return json(
          route,
          {
            id: id(201),
            connection_id: connectionId,
            kind: 'discover',
            state: 'succeeded',
            health: 'healthy',
            created_at: timestamp,
            finished_at: timestamp,
            retry_at: null,
            workspace_slug: 'my-team',
            projects: [{ id: 'private-project-id', name: 'Previous tenant project' }],
            complete: true,
          },
          202,
        );
      }
      return json(route, connection());
    });
    await page.route(`${apiPath()}*`, async (route) => {
      if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
      if (delayed === 'read' || route.request().method() === 'POST') {
        entered?.();
        await delayedResponse;
      }
      if (route.request().method() === 'POST')
        return json(
          route,
          { ...connection(id(103)), display_name: 'Previous tenant creation' },
          201,
        );
      return json(route, { items: [connection()], next_cursor: null });
    });
    const staleResponse = page.waitForResponse((response) => {
      const pathname = new URL(response.url()).pathname;
      const method = response.request().method();
      if (delayed === 'operation')
        return pathname.endsWith(`${connectionId}/operations`) && method === 'POST';
      return (
        pathname === new URL(apiPath()).pathname && method === (delayed === 'read' ? 'GET' : 'POST')
      );
    });
    await page.goto(routePath());
    if (delayed === 'mutation') {
      await page.getByLabel('Connection name').fill('Previous tenant creation');
      await page.getByLabel('Workspace slug', { exact: true }).fill('my-team');
      await page.getByLabel('Plane API key').fill(syntheticKey);
      await page.getByRole('button', { name: 'Add connection', exact: true }).click();
      await expect(page.getByLabel('Plane API key')).toHaveValue('');
    } else if (delayed === 'operation') {
      await page.getByLabel('Inspect connection').selectOption(connectionId);
      await page.getByRole('button', { name: 'Discover projects', exact: true }).click();
    }
    await waiting;
    await page.getByLabel('Organization', { exact: true }).selectOption(otherOrganizationId);
    await expect(page).toHaveURL(new RegExp(`${otherOrganizationId}/connections/plane$`));
    await expect(
      page
        .getByLabel('Inspect connection')
        .getByRole('option', { name: /Other tenant connection/ }),
    ).toHaveCount(1);
    release?.();
    await (await staleResponse).finished();
    await page.evaluate(
      () =>
        new Promise<void>((done) =>
          requestAnimationFrame(() => requestAnimationFrame(() => done())),
        ),
    );
    await expect(page.getByText('Previous tenant project')).toHaveCount(0);
    await expect(page.getByText('Previous tenant creation')).toHaveCount(0);
    await expect(page.getByText(/Plane connection added/)).toHaveCount(0);
    await expect(page.getByText(/Workspace discovery completed/)).toHaveCount(0);
    await expect(page.getByLabel('Plane API key')).toHaveValue('');
  });
}

test('Delayed CSRF acquisition does not dispatch a mutation after an organization switch', async ({
  page,
}) => {
  await common(page);
  let release: (() => void) | undefined;
  let entered: (() => void) | undefined;
  const waiting = new Promise<void>((resolve) => {
    entered = resolve;
  });
  const csrfDelay = new Promise<void>((resolve) => {
    release = resolve;
  });
  let mutationCount = 0;
  const staleResponse = page.waitForResponse(`${managerUrl}/api/v1/auth/csrf-token`);
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, async (route) => {
    entered?.();
    await csrfDelay;
    return json(route, { csrf_token: 'c'.repeat(43) });
  });
  for (const organization of [organizationId, otherOrganizationId]) {
    await page.route(`${apiPath(organization)}*`, async (route) => {
      if (route.request().method() === 'POST') mutationCount += 1;
      return json(route, { items: [], next_cursor: null });
    });
  }
  await page.goto(routePath());
  await page.getByLabel('Connection name').fill('A pending connection');
  await page.getByLabel('Workspace slug', { exact: true }).fill('my-team');
  await page.getByLabel('Plane API key').fill(syntheticKey);
  await page.getByRole('button', { name: 'Add connection', exact: true }).click();
  await waiting;
  await page.getByLabel('Organization', { exact: true }).selectOption(otherOrganizationId);
  await expect(page).toHaveURL(new RegExp(`${otherOrganizationId}/connections/plane$`));
  release?.();
  await (await staleResponse).finished();
  await page.evaluate(
    () =>
      new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
  await expect(page.getByLabel('Connection name')).toHaveValue('');
  expect(mutationCount).toBe(0);
});

test('Delayed authentication failure cannot navigate after leaving the connection route in the same organization', async ({
  page,
}) => {
  await common(page);
  let release: (() => void) | undefined;
  let entered: (() => void) | undefined;
  const waiting = new Promise<void>((resolve) => {
    entered = resolve;
  });
  const delayedResponse = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route(`${apiPath()}*`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
    if (route.request().method() === 'POST') {
      entered?.();
      await delayedResponse;
      return json(
        route,
        { error: { code: 'authentication_required', message: syntheticKey, request_id: id(8000) } },
        401,
      );
    }
    return json(route, { items: [], next_cursor: null });
  });
  await page.route(`${managerUrl}/api/v1/organizations/${organizationId}`, (route) =>
    json(route, membership(organizationId)),
  );
  await page.route(`${managerUrl}/api/v1/organizations/${organizationId}/members*`, (route) =>
    json(route, { items: [], next_cursor: null }),
  );
  await page.goto(routePath());
  await page.getByLabel('Connection name').fill('A pending connection');
  await page.getByLabel('Workspace slug', { exact: true }).fill('my-team');
  await page.getByLabel('Plane API key').fill(syntheticKey);
  const staleResponse = page.waitForResponse(
    (response) => response.url() === apiPath() && response.request().method() === 'POST',
  );
  await page.getByRole('button', { name: 'Add connection', exact: true }).click();
  await waiting;
  await expect(page.getByLabel('Plane API key')).toHaveValue('');
  await page.getByRole('link', { name: 'Engineering', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Engineering', exact: true })).toBeVisible();
  release?.();
  await (await staleResponse).finished();
  await page.evaluate(
    () =>
      new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
  await expect(page).toHaveURL(new RegExp(`/organizations/${organizationId}$`));
  await expect(page.getByRole('heading', { name: 'Engineering', exact: true })).toBeVisible();
  await expect(page.locator('body')).not.toContainText(syntheticKey);
  await expect(page.getByText(id(8000))).toHaveCount(0);
});
