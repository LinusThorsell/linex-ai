import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';

const managerUrl = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const uiUrl = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const timestamp = '2026-10-26T12:00:00Z';
const canary = 'synthetic-github-browser-secret-canary';
const id = (index: number) => `01991e31-6b31-7000-8000-${index.toString().padStart(12, '0')}`;
const org = id(1);
const otherOrg = id(2);
const connectionId = id(101);
const secondConnection = id(102);
const operationId = id(201);
const repositoryId = '9007199254740993';
const secondRepository = '9007199254740994';
const path = (organization = org, admin = false) =>
  `/${admin ? 'admin/' : ''}organizations/${organization}/connections/github`;
const api = (organization = org, admin = false) =>
  `${managerUrl}/api/v1${path(organization, admin)}`;
function connection(connection = connectionId) {
  return {
    id: connection,
    installation_id: connection === connectionId ? '123' : '124',
    display_name: 'Shared GitHub',
    account_id: '88',
    account_name: 'example',
    state: 'active',
    revision: 2,
    created_at: timestamp,
    verified_at: timestamp,
  };
}
function repository(repository = repositoryId, health = 'unchecked') {
  return {
    id: repository,
    display_name: 'example/duplicate-name',
    default_branch: 'main',
    archived: false,
    disabled: false,
    health,
    missing_permissions: [],
    checked_at: null,
    invalidated_at: null,
  };
}
function operation(state = 'pending', health = 'unchecked', kind = 'repository_check') {
  return {
    id: operationId,
    connection_id: connectionId,
    repository_id: kind === 'authorization' ? null : repositoryId,
    kind,
    state,
    health,
    created_at: timestamp,
    finished_at: state === 'pending' ? null : timestamp,
    retry_at: null,
    expires_at: null,
  };
}
function membership(organization: string, role = 'owner') {
  return {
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
      'access-control-allow-headers':
        'Content-Type, X-CSRF-Token, Idempotency-Key, If-Match, X-Linex-Admin-Reason',
    },
    body: status === 204 ? undefined : JSON.stringify(body),
  });
}
async function common(page: Page, options: { role?: string; administrator?: boolean } = {}) {
  await page.route(`${managerUrl}/api/v1/**`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/api/v1/me')
      return json(route, {
        id: id(9000),
        github_login: 'github-owner',
        display_name: 'GitHub Owner',
        verified_email_status: 'available',
        invitation_eligible: true,
        organization_access: 'available',
        platform_administrator: options.administrator ?? false,
      });
    if (pathname === '/api/v1/me/organizations')
      return json(route, {
        items: [membership(org, options.role), membership(otherOrg, options.role)],
        next_cursor: null,
      });
    if (pathname === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (
      pathname === `/api/v1/organizations/${org}` ||
      pathname === `/api/v1/organizations/${otherOrg}`
    )
      return json(route, membership(pathname.endsWith(org) ? org : otherOrg, options.role));
    if (pathname.endsWith('/members')) return json(route, { items: [], next_cursor: null });
    if (route.request().method() === 'GET' && pathname.endsWith('/connections/plane'))
      return json(route, { items: [], next_cursor: null });
    return json(
      route,
      { error: { code: 'not_found', message: 'Unavailable', request_id: id(8000) } },
      404,
    );
  });
}
function authorization(url: string | null = null) {
  return {
    connection: connection(),
    operation: operation('pending', 'unchecked', 'authorization'),
    authorization_url: url,
  };
}
async function form(page: Page, name = 'Shared GitHub') {
  await page.getByLabel('Connection name').fill(name);
  await page.getByLabel('Installation ID', { exact: true }).fill('123');
}

// Real provider, cryptographic, session and PostgreSQL behavior have separate
// contracts. These browser fixtures isolate rendering, authority and async scope.
test('Owner inspects exact repository IDs, checks access and removes through the keyboard with accessible confirmation', async ({
  page,
}) => {
  await common(page);
  let checked = false;
  let removed = false;
  let checks = 0;
  await page.route(`${api()}/**`, async (route) => {
    const request = route.request();
    if (request.method() === 'OPTIONS') return json(route, undefined, 204);
    if (request.method() === 'DELETE') {
      expect(request.headers()['if-match']).toBe('"rev-2"');
      expect(request.headers()['x-csrf-token']).toBeTruthy();
      expect(request.headers()['content-type']).toBe('application/json');
      removed = true;
      return json(route, undefined, 204);
    }
    if (request.url().endsWith('/checks')) {
      expect(request.postDataJSON()).toEqual({ repository_id: repositoryId });
      expect(request.headers()['idempotency-key']).toBeTruthy();
      expect(request.headers()['if-match']).toBe('"rev-2"');
      checks += 1;
      return json(route, operation(), 202);
    }
    if (request.url().includes('/operations/')) {
      checked = true;
      return json(route, operation('succeeded', 'ready'));
    }
    if (request.url().includes('/repositories'))
      return json(route, {
        items: [
          repository(repositoryId, checked ? 'ready' : 'unchecked'),
          repository(secondRepository),
        ],
        next_cursor: null,
        revision: 2,
      });
    return json(route, connection());
  });
  await page.route(`${api()}*`, (route) =>
    json(route, {
      items: removed
        ? [connection(secondConnection)]
        : [connection(), connection(secondConnection)],
      next_cursor: null,
      authorization_available: true,
    }),
  );
  await page.goto(path());
  const select = page.getByLabel('Inspect connection');
  await expect(select).toBeVisible();
  await expect(select.getByRole('option')).toHaveText([
    'Choose a connection',
    `Shared GitHub · installation 123 · ${connectionId}`,
    `Shared GitHub · installation 124 · ${secondConnection}`,
  ]);
  await select.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByLabel('Selected repository')).toBeEnabled();
  const repositories = page.getByLabel('Selected repository');
  await expect(repositories.getByRole('option')).toHaveText([
    'Choose a repository',
    `example/duplicate-name · ${repositoryId}`,
    `example/duplicate-name · ${secondRepository}`,
  ]);
  await repositories.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('region', { name: `Repository ${repositoryId}` })).toBeVisible();
  await page.getByRole('button', { name: 'Check repository access', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Repository access check completed.', { exact: true })).toBeVisible();
  expect(checks).toBe(1);
  await expect(page.getByText('Permissions confirmed', { exact: true }).first()).toBeVisible();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Remove connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toBeVisible();
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Remove GitHub connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('GitHub connection removed. New use has stopped.')).toBeVisible();
  await expect(select).toBeFocused();
});

test('Connect sends exact string identifiers and only navigates to the fixed GitHub authorization endpoint', async ({
  page,
}) => {
  await common(page);
  let submitted = false;
  const messages: string[] = [];
  page.on('console', (message) => messages.push(message.text()));
  await page.route(`${api()}*`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({
        display_name: 'Shared GitHub',
        installation_id: '123',
      });
      expect(route.request().headers()['x-csrf-token']).toBeTruthy();
      expect(route.request().headers()['idempotency-key']).toBeTruthy();
      submitted = true;
      return json(
        route,
        authorization(
          'https://github.com/login/oauth/authorize?client_id=example&state=synthetic-browser-state',
        ),
        202,
      );
    }
    return json(route, { items: [], next_cursor: null, authorization_available: true });
  });
  await page.route('https://github.com/login/oauth/authorize**', (route) =>
    route.fulfill({ status: 200, contentType: 'text/html', body: '<h1>GitHub authorization</h1>' }),
  );
  await page.goto(path());
  await expect(page.getByLabel('Installation ID', { exact: true })).toHaveAccessibleDescription(
    /Configure.*Settings → GitHub Apps.*installations\/123456/,
  );
  const installationHelp = page.getByRole('link', {
    name: 'Installed GitHub Apps (opens in a new tab)',
  });
  await expect(installationHelp).toHaveAttribute(
    'href',
    'https://github.com/settings/installations',
  );
  await expect(installationHelp).toHaveAttribute('target', '_blank');
  await form(page);
  await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
  await expect(page).toHaveURL(/^https:\/\/github\.com\/login\/oauth\/authorize\?/);
  expect(submitted).toBe(true);
  expect(messages.join('\n')).not.toContain(canary);
});

for (const state of ['succeeded', 'failed']) {
  test(`A ${state} metadata-only check confirms access without claiming branch readiness`, async ({
    page,
  }) => {
    await common(page);
    let checked = false;
    await page.route(`${api()}/**`, async (route) => {
      const { pathname } = new URL(route.request().url());
      if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
      if (pathname.endsWith('/checks')) return json(route, operation(), 202);
      if (pathname.includes('/operations/')) {
        checked = true;
        return json(route, operation(state, 'unchecked'));
      }
      if (pathname.endsWith('/repositories')) {
        return json(route, {
          items: [{ ...repository(), checked_at: checked ? timestamp : null }],
          next_cursor: null,
          revision: 2,
        });
      }
      return json(route, connection());
    });
    await page.route(`${api()}*`, (route) =>
      json(route, { items: [connection()], next_cursor: null, authorization_available: true }),
    );
    await page.goto(path());
    await page.getByLabel('Inspect connection').selectOption(connectionId);
    await page.getByLabel('Selected repository').selectOption(repositoryId);
    await page.getByRole('button', { name: 'Check repository access', exact: true }).click();
    const repositoryPanel = page.getByRole('region', { name: `Repository ${repositoryId}` });
    await expect(repositoryPanel.getByText('Branch readiness unverified')).toBeVisible();
    await expect(page.getByText('Repository access and App permissions confirmed.')).toBeVisible();
    await expect(page.getByText('Status: failed. Not checked.')).toHaveCount(0);
  });
}

function discoveredInstallations(state = 'succeeded') {
  return {
    discovery_id: operationId,
    state,
    health: 'ready',
    expires_at: timestamp,
    installations: [
      { installation_id: repositoryId, account_name: 'Shared account' },
      { installation_id: secondRepository, account_name: 'Shared account' },
    ],
    next_cursor: null,
  };
}

test('Owner authorizes GitHub, chooses an installation by account, and sends its exact ID for verification', async ({
  page,
}) => {
  await common(page);
  let discoveryStarted = false;
  let connected = false;
  const providerAuthorization = 'https://github.com/login/oauth/authorize?client_id=example';
  await page.route(`${api()}**`, async (route) => {
    const request = route.request();
    if (request.method() === 'OPTIONS') return json(route, undefined, 204);
    const url = new URL(request.url());
    if (url.pathname.endsWith('/discoveries')) {
      expect(request.method()).toBe('POST');
      expect(request.postDataJSON()).toEqual({});
      expect(request.headers()['x-csrf-token']).toBeTruthy();
      discoveryStarted = true;
      return json(
        route,
        { discovery: discoveredInstallations('pending'), authorization_url: providerAuthorization },
        202,
      );
    }
    if (url.pathname.endsWith(`/discoveries/${operationId}`))
      return json(route, discoveredInstallations());
    if (request.method() === 'POST') {
      expect(request.postDataJSON()).toEqual({
        installation_id: secondRepository,
        display_name: 'Shared account',
      });
      connected = true;
      return json(route, authorization(providerAuthorization), 202);
    }
    return json(route, {
      items: [],
      next_cursor: null,
      authorization_available: true,
      discovery_available: true,
    });
  });
  await page.route('https://github.com/login/oauth/authorize**', (route) =>
    route.fulfill({ status: 200, contentType: 'text/html', body: '<h1>GitHub authorization</h1>' }),
  );

  await page.goto(path());
  await expect(page.getByLabel('Installation ID', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Find installations with GitHub' }).click();
  await expect(page).toHaveURL(providerAuthorization);
  expect(discoveryStarted).toBe(true);

  await page.goto(`${path()}?discovery=${operationId}`);
  const picker = page.getByLabel('GitHub installation', { exact: true });
  await expect(
    picker.getByRole('option', { name: `Shared account · ${repositoryId}` }),
  ).toHaveCount(1);
  await picker.focus();
  await page.keyboard.press('End');
  await expect(picker).toHaveValue(secondRepository);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  await page.getByRole('button', { name: 'Connect selected installation' }).click();
  await expect(page).toHaveURL(providerAuthorization);
  expect(connected).toBe(true);
});

for (const delay of ['read', 'start'] as const) {
  test(`Late installation discovery ${delay} cannot change another organization or redirect it`, async ({
    page,
  }) => {
    await common(page);
    let release!: () => void;
    let entered!: () => void;
    const hold = new Promise<void>((resolve) => (release = resolve));
    const waiting = new Promise<void>((resolve) => (entered = resolve));
    const list = {
      items: [],
      next_cursor: null,
      authorization_available: true,
      discovery_available: true,
    };
    await page.route(`${api(otherOrg)}**`, (route) =>
      route.request().method() === 'OPTIONS' ? json(route, undefined, 204) : json(route, list),
    );
    await page.route(`${api()}**`, async (route) => {
      const request = route.request();
      if (request.method() === 'OPTIONS') return json(route, undefined, 204);
      if (request.url().includes('/discoveries')) {
        entered();
        await hold;
        return request.method() === 'POST'
          ? json(
              route,
              {
                discovery: discoveredInstallations('pending'),
                authorization_url: 'https://github.com/login/oauth/authorize?client_id=old-route',
              },
              202,
            )
          : json(route, discoveredInstallations());
      }
      return json(route, list);
    });
    let redirects = 0;
    await page.route('https://github.com/login/oauth/authorize**', (route) => {
      redirects += 1;
      return route.fulfill({ status: 200, body: 'Unexpected authorization' });
    });

    await page.goto(delay === 'read' ? `${path()}?discovery=${operationId}` : path());
    if (delay === 'start') {
      await page.getByRole('button', { name: 'Find installations with GitHub' }).click();
    }
    await waiting;
    const completed = page.waitForResponse(
      (response) =>
        response.url().includes('/discoveries') &&
        response.request().method() === (delay === 'start' ? 'POST' : 'GET'),
    );
    await page.getByLabel('Organization', { exact: true }).selectOption(otherOrg);
    await expect(page).toHaveURL(new RegExp(`${otherOrg}/connections/github$`));
    release();
    await (await completed).finished();
    await expect(
      page.getByRole('button', { name: 'Find installations with GitHub' }),
    ).toBeVisible();
    await expect(page.getByLabel('GitHub installation', { exact: true })).toHaveCount(0);
    expect(redirects).toBe(0);
  });
}

test('Untrusted authorization URLs are rejected without rendering or navigating them', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    route.request().method() === 'POST'
      ? json(route, authorization(`https://github.com.attacker.invalid/${canary}`), 202)
      : json(route, { items: [], next_cursor: null, authorization_available: true }),
  );
  await page.goto(path());
  await form(page);
  await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText(
    'could not verify the GitHub authorization address',
  );
  await expect(page).toHaveURL(new RegExp(`${org}/connections/github$`));
  await expect(page.locator('body')).not.toContainText(canary);
});

test('An already-processed authorization reloads an incomplete keyset page without appending a creation', async ({
  page,
}) => {
  await common(page);
  let reads = 0;
  await page.route(`${api()}*`, (route) => {
    if (route.request().method() === 'POST')
      return json(route, { ...authorization(), connection: connection(id(103)) }, 202);
    reads += 1;
    const cursor = new URL(route.request().url()).searchParams.get('cursor');
    return json(route, {
      items: cursor ? [connection(secondConnection), connection(id(103))] : [connection()],
      next_cursor: cursor ? null : 'next-page',
      authorization_available: true,
    });
  });
  await page.goto(path());
  await form(page);
  await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
  await expect(page.getByText(/already been processed/)).toBeVisible();
  expect(reads).toBe(2);
  await expect(page.getByLabel('Inspect connection').getByRole('option')).toHaveCount(2);
  await page.getByRole('button', { name: 'Load more connections' }).click();
  await expect(page.getByLabel('Inspect connection').getByRole('option')).toHaveCount(4);
});

test('Members do not query organization connection metadata or receive management controls', async ({
  page,
}) => {
  await common(page, { role: 'member' });
  let requests = 0;
  await page.route(`${api()}**`, (route) => {
    requests += 1;
    return json(route, {}, 403);
  });
  await page.goto(path());
  await expect(page.getByRole('heading', { name: 'Owner access required' })).toBeVisible();
  await expect(page.getByLabel('Installation ID')).toHaveCount(0);
  expect(requests).toBe(0);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('Unconfigured App preserves metadata and removal but disables provider actions', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    json(route, { items: [connection()], next_cursor: null, authorization_available: false }),
  );
  await page.route(`${api()}/**`, (route) =>
    json(
      route,
      route.request().url().includes('/repositories')
        ? { items: [repository()], next_cursor: null, revision: 2 }
        : connection(),
    ),
  );
  await page.goto(path());
  await expect(
    page.getByText('GitHub App authorization unavailable', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: 'Continue with GitHub', exact: true }),
  ).toBeDisabled();
  await page.getByLabel('Inspect connection').selectOption(connectionId);
  await expect(
    page.getByRole('button', { name: 'Verify and refresh repositories', exact: true }),
  ).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Remove connection', exact: true })).toBeEnabled();
});

test('Missing permissions and removal have actionable guidance and failed provider messages stay private', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    json(route, { items: [connection()], next_cursor: null, authorization_available: true }),
  );
  await page.route(`${api()}/**`, (route) =>
    json(
      route,
      route.request().url().includes('/repositories')
        ? {
            items: [
              {
                ...repository(repositoryId, 'permission_missing'),
                missing_permissions: [{ permission: 'contents', level: 'write' }],
              },
              { ...repository(secondRepository, 'removed'), invalidated_at: timestamp },
            ],
            next_cursor: null,
            revision: 2,
          }
        : connection(),
    ),
  );
  await page.goto(path());
  await page.getByLabel('Inspect connection').selectOption(connectionId);
  await page.getByLabel('Selected repository').selectOption(repositoryId);
  await expect(page.getByText('Missing permissions: contents: write')).toBeVisible();
  await page.getByLabel('Selected repository').selectOption(secondRepository);
  await expect(page.getByText(/removed from the installation/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Check repository access' })).toBeDisabled();
});

for (const delayed of ['read', 'connect', 'check', 'poll', 'remove', 'refresh'] as const) {
  test(`Delayed ${delayed} cannot restore data, feedback, or navigation after an organization switch`, async ({
    page,
  }) => {
    await common(page);
    let release: (() => void) | undefined;
    let entered: (() => void) | undefined;
    const waiting = new Promise<void>((done) => {
      entered = done;
    });
    const hold = new Promise<void>((done) => {
      release = done;
    });
    await page.route(`${api(otherOrg)}*`, (route) =>
      json(route, {
        items: [{ ...connection(secondConnection), display_name: 'Other tenant connection' }],
        next_cursor: null,
        authorization_available: true,
      }),
    );
    await page.route(`${api()}/**`, async (route) => {
      const request = route.request();
      if (request.method() === 'OPTIONS') return json(route, undefined, 204);
      const held =
        (delayed === 'check' && request.url().endsWith('/checks')) ||
        (delayed === 'poll' && request.url().includes('/operations/')) ||
        (delayed === 'remove' && request.method() === 'DELETE') ||
        (delayed === 'refresh' && request.url().endsWith('/authorizations'));
      if (held) {
        entered?.();
        await hold;
      }
      if (request.method() === 'DELETE') return json(route, undefined, 204);
      if (request.url().endsWith('/authorizations'))
        return json(
          route,
          authorization('https://github.com/login/oauth/authorize?state=previous-organization'),
          202,
        );
      if (request.method() === 'POST') return json(route, operation(), 202);
      if (request.url().includes('/operations/'))
        return json(route, operation('succeeded', 'ready'));
      if (request.url().includes('/repositories'))
        return json(route, { items: [repository()], next_cursor: null, revision: 2 });
      return json(route, connection());
    });
    await page.route(`${api()}*`, async (route) => {
      if (route.request().method() === 'OPTIONS') return json(route, undefined, 204);
      if (delayed === 'read' || route.request().method() === 'POST') {
        entered?.();
        await hold;
      }
      return route.request().method() === 'POST'
        ? json(
            route,
            authorization('https://github.com/login/oauth/authorize?state=previous-organization'),
            202,
          )
        : json(route, { items: [connection()], next_cursor: null, authorization_available: true });
    });
    const stale = page.waitForResponse((response) => {
      const url = new URL(response.url());
      const method = response.request().method();
      return delayed === 'read'
        ? url.pathname === new URL(api()).pathname && method === 'GET'
        : delayed === 'connect'
          ? url.pathname === new URL(api()).pathname && method === 'POST'
          : delayed === 'check'
            ? url.pathname.endsWith('/checks') && method === 'POST'
            : delayed === 'poll'
              ? url.pathname.includes('/operations/')
              : delayed === 'remove'
                ? method === 'DELETE'
                : url.pathname.endsWith('/authorizations');
    });
    await page.goto(path());
    if (delayed === 'connect') {
      await form(page);
      await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
    }
    if (['check', 'poll', 'remove', 'refresh'].includes(delayed)) {
      await page.getByLabel('Inspect connection').selectOption(connectionId);
      if (delayed === 'remove') {
        await page.getByRole('button', { name: 'Remove connection', exact: true }).click();
        await page.getByRole('button', { name: 'Remove GitHub connection', exact: true }).click();
      } else if (delayed === 'refresh')
        await page
          .getByRole('button', { name: 'Verify and refresh repositories', exact: true })
          .click();
      else {
        await page.getByLabel('Selected repository').selectOption(repositoryId);
        await page.getByRole('button', { name: 'Check repository access', exact: true }).click();
      }
    }
    await waiting;
    await page.getByLabel('Organization', { exact: true }).selectOption(otherOrg);
    await expect(page).toHaveURL(new RegExp(`${otherOrg}/connections/github$`));
    await expect(
      page
        .getByLabel('Inspect connection')
        .getByRole('option', { name: /Other tenant connection/ }),
    ).toHaveCount(1);
    release?.();
    // A bodyless 204 has no body completion to wait for after route delivery.
    if (delayed === 'remove') await stale;
    else await (await stale).finished();
    await page.evaluate(
      () =>
        new Promise<void>((done) =>
          requestAnimationFrame(() => requestAnimationFrame(() => done())),
        ),
    );
    await expect(page).toHaveURL(new RegExp(`${otherOrg}/connections/github$`));
    await expect(page.getByRole('heading', { name: /Shared GitHub/ })).toHaveCount(0);
    await expect(page.getByText('Repository access check completed.', { exact: true })).toHaveCount(
      0,
    );
    await expect(page.getByText('GitHub connection removed. New use has stopped.')).toHaveCount(0);
    await expect(page.getByLabel('Connection name')).toHaveValue('');
  });
}

test('Delayed CSRF does not dispatch connect after switching organizations', async ({ page }) => {
  await common(page);
  let release: (() => void) | undefined;
  let entered: (() => void) | undefined;
  const waiting = new Promise<void>((done) => {
    entered = done;
  });
  const hold = new Promise<void>((done) => {
    release = done;
  });
  let posts = 0;
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, async (route) => {
    entered?.();
    await hold;
    return json(route, { csrf_token: 'c'.repeat(43) });
  });
  for (const organization of [org, otherOrg])
    await page.route(`${api(organization)}*`, (route) => {
      if (route.request().method() === 'POST') posts += 1;
      return json(route, { items: [], next_cursor: null, authorization_available: true });
    });
  const stale = page.waitForResponse(`${managerUrl}/api/v1/auth/csrf-token`);
  await page.goto(path());
  await form(page);
  await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
  await waiting;
  await page.getByLabel('Organization', { exact: true }).selectOption(otherOrg);
  await expect(page).toHaveURL(new RegExp(`${otherOrg}/connections/github$`));
  release?.();
  await (await stale).finished();
  await page.evaluate(
    () =>
      new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
  expect(posts).toBe(0);
});

test('A delayed authentication failure cannot navigate after leaving the connection route in the same organization', async ({
  page,
}) => {
  await common(page);
  let release: (() => void) | undefined;
  let entered: (() => void) | undefined;
  const waiting = new Promise<void>((done) => {
    entered = done;
  });
  const hold = new Promise<void>((done) => {
    release = done;
  });
  await page.route(`${api()}*`, async (route) => {
    if (route.request().method() === 'POST') {
      entered?.();
      await hold;
      return json(
        route,
        { error: { code: 'authentication_required', message: canary, request_id: id(8000) } },
        401,
      );
    }
    return json(route, { items: [], next_cursor: null, authorization_available: true });
  });
  await page.goto(path());
  await form(page);
  const stale = page.waitForResponse(
    (response) => response.url() === api() && response.request().method() === 'POST',
  );
  await page.getByRole('button', { name: 'Continue with GitHub', exact: true }).click();
  await waiting;
  await page.getByRole('link', { name: 'Engineering', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Engineering', exact: true })).toBeVisible();
  release?.();
  await (await stale).finished();
  await page.evaluate(
    () =>
      new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
  await expect(page).toHaveURL(new RegExp(`/organizations/${org}$`));
  await expect(page.getByText(id(8000))).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText(canary);
});

const completion = (administrative = false, organization = org) =>
  `/connections/github/complete?organization_id=${organization}&connection_id=${connectionId}&operation_id=${operationId}&administrative=${administrative}`;
test('Completion fresh-authorizes Owner scope, reports authorization and keeps provider secrets out of the DOM and storage', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}/**`, (route) =>
    json(route, operation('succeeded', 'unchecked', 'authorization')),
  );
  await page.goto(completion());
  await expect(
    page.getByRole('heading', { name: 'Installation verified', exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('link', { name: 'Open GitHub connections' })).toHaveAttribute(
    'href',
    path(),
  );
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  const stored = await page.evaluate(() =>
    JSON.stringify({ local: { ...localStorage }, session: { ...sessionStorage } }),
  );
  expect(stored).not.toContain(canary);
  await expect(page.locator('body')).not.toContainText(canary);
});

test('Delayed completion polling cannot restore results after switching organization routes', async ({
  page,
}) => {
  await common(page);
  let release: (() => void) | undefined;
  let entered: (() => void) | undefined;
  const waiting = new Promise<void>((done) => {
    entered = done;
  });
  const hold = new Promise<void>((done) => {
    release = done;
  });
  await page.route(`${api()}/**`, async (route) => {
    entered?.();
    await hold;
    return json(route, operation('succeeded', 'unchecked', 'authorization'));
  });
  await page.route(`${api(otherOrg)}*`, (route) =>
    json(route, { items: [], next_cursor: null, authorization_available: true }),
  );
  const stale = page.waitForResponse(`${api()}/${connectionId}/operations/${operationId}`);
  await page.goto(completion());
  await waiting;
  await page.getByLabel('Organization', { exact: true }).selectOption(otherOrg);
  await expect(page).toHaveURL(new RegExp(`${otherOrg}/connections/github$`));
  release?.();
  await (await stale).finished();
  await page.evaluate(
    () =>
      new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
  );
  await expect(
    page.getByRole('heading', { name: 'Installation verified', exact: true }),
  ).toHaveCount(0);
  await expect(page.getByText(/GitHub installation verified\./)).toHaveCount(0);
});

test('Admin connections and completion require a fresh reason and use only audited endpoints', async ({
  page,
}) => {
  await common(page, { administrator: true });
  let reads = 0;
  const reasons: string[] = [];
  await page.route(`${managerUrl}/api/v1/admin/organizations/${org}`, (route) => {
    reasons.push(route.request().headers()['x-linex-admin-reason']);
    return json(route, membership(org));
  });
  await page.route(`${api(org, true)}*`, (route) => {
    reads += 1;
    reasons.push(route.request().headers()['x-linex-admin-reason']);
    return json(route, { items: [connection()], next_cursor: null, authorization_available: true });
  });
  await page.route(`${api(org, true)}/**`, (route) => {
    reasons.push(route.request().headers()['x-linex-admin-reason']);
    return json(route, operation('succeeded', 'unchecked', 'authorization'));
  });
  await page.goto(path(org, true));
  await expect(page.getByLabel('Administrative reason')).toBeVisible();
  expect(reads).toBe(0);
  await page.getByLabel('Administrative reason').fill('Installation support');
  await page.getByRole('button', { name: 'Open audited connections', exact: true }).click();
  await expect(page.getByLabel('Inspect connection')).toBeVisible();
  expect(reasons.every((reason) => reason === 'Installation support')).toBe(true);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
  reasons.length = 0;
  await page.goto(completion(true));
  await expect(page.getByLabel('Administrative reason')).toHaveValue('');
  expect(reasons).toHaveLength(0);
  await page.getByLabel('Administrative reason').fill('Review authorization result');
  await page.getByRole('button', { name: 'Open audited result', exact: true }).click();
  await expect(
    page.getByRole('heading', { name: 'Installation verified', exact: true }),
  ).toBeVisible();
  expect(reasons.every((reason) => reason === 'Review authorization result')).toBe(true);
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);
});

test('Rate limits retain safe retry guidance and API errors show only safe request IDs', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    json(route, { items: [connection()], next_cursor: null, authorization_available: true }),
  );
  await page.route(`${api()}/**`, (route) => {
    if (route.request().url().includes('/repositories'))
      return json(route, { items: [repository()], next_cursor: null, revision: 2 });
    if (route.request().url().endsWith('/checks')) return json(route, operation(), 202);
    if (route.request().url().includes('/operations/'))
      return json(route, {
        ...operation('failed', 'rate_limited'),
        retry_at: '2026-10-26T13:00:00Z',
      });
    return json(route, connection());
  });
  await page.goto(path());
  await page.getByLabel('Inspect connection').selectOption(connectionId);
  await page.getByLabel('Selected repository').selectOption(repositoryId);
  await page.getByRole('button', { name: 'Check repository access' }).click();
  await expect(
    page.getByText('GitHub has paused requests.', { exact: false }).first(),
  ).toBeVisible();
  await expect(page.getByText(/^Retry after /)).toBeVisible();
  await page.route(`${api()}*`, (route) =>
    json(route, { error: { code: 'forbidden', message: canary, request_id: id(8000) } }, 403),
  );
  await page.reload();
  await expect(page.getByRole('alert')).toContainText(
    'You do not have permission to perform this action.',
  );
  await expect(page.getByRole('alert')).toContainText(id(8000));
  await expect(page.locator('body')).not.toContainText(canary);
});

test('Invalid completion parameters provide a safe restart path without querying a tenant', async ({
  page,
}) => {
  await common(page);
  let calls = 0;
  await page.route(`${api()}**`, (route) => {
    calls += 1;
    return json(route, {}, 403);
  });
  await page.goto(
    `/connections/github/complete?organization_id=${org}&code=${canary}&administrative=false`,
  );
  await expect(page.getByRole('alert')).toContainText('could not be completed');
  await expect(
    page.getByRole('link', { name: 'Your organizations', exact: true }).last(),
  ).toBeVisible();
  await expect(page.locator('body')).not.toContainText(canary);
  expect(calls).toBe(0);
});

test('Current-scope revocation clears previously loaded data and management controls', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    json(route, { items: [connection()], next_cursor: null, authorization_available: true }),
  );
  await page.route(`${api()}/**`, (route) => {
    if (route.request().url().endsWith('/checks'))
      return json(
        route,
        { error: { code: 'forbidden', message: canary, request_id: id(8000) } },
        403,
      );
    return json(
      route,
      route.request().url().includes('/repositories')
        ? { items: [repository()], next_cursor: null, revision: 2 }
        : connection(),
    );
  });
  await page.goto(path());
  await page.getByLabel('Inspect connection').selectOption(connectionId);
  await page.getByLabel('Selected repository').selectOption(repositoryId);
  await page.getByRole('button', { name: 'Check repository access' }).click();
  await expect(
    page.getByRole('heading', { name: 'Owner access required', exact: true }),
  ).toBeVisible();
  await expect(page.getByLabel('Inspect connection')).toHaveCount(0);
  await expect(page.getByRole('region', { name: `Repository ${repositoryId}` })).toHaveCount(0);
  await expect(page.getByRole('alert')).toContainText(id(8000));
  await expect(page.locator('body')).not.toContainText(canary);
});

test('A failed metadata read does not claim an empty installation list or missing App configuration', async ({
  page,
}) => {
  await common(page);
  await page.route(`${api()}*`, (route) =>
    json(
      route,
      { error: { code: 'service_unavailable', message: canary, request_id: id(8000) } },
      503,
    ),
  );
  await page.goto(path());
  await expect(
    page.getByRole('heading', { name: 'Connection list unavailable', exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole('heading', { name: 'No GitHub connections', exact: true }),
  ).toHaveCount(0);
  await expect(page.getByText('GitHub App authorization unavailable', { exact: true })).toHaveCount(
    0,
  );
  await expect(
    page.getByRole('button', { name: 'Continue with GitHub', exact: true }),
  ).toBeDisabled();
  await expect(page.locator('body')).not.toContainText(canary);
});
