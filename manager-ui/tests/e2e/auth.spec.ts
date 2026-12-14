import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Route } from '@playwright/test';

const managerUrl = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const providerUrl = process.env.LINEX_E2E_PROVIDER_URL ?? 'http://github-oauth.localhost:18081';
const uiUrl = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const timestamp = '2026-09-06T12:00:00Z';

const corsHeaders = {
  'access-control-allow-credentials': 'true',
  'access-control-allow-origin': uiUrl,
};

async function fulfillJson(route: Route, body: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: corsHeaders,
    body: JSON.stringify(body),
  });
}

function syntheticId(index: number): string {
  return `01991e31-6b31-7000-8000-${index.toString().padStart(12, '0')}`;
}

function organization(id: string, displayName: string) {
  return {
    id,
    display_name: displayName,
    state: 'active' as const,
    revision: 1,
    created_at: timestamp,
    updated_at: timestamp,
    suspended_at: null,
  };
}

function currentOrganization(id: string, displayName: string, membershipIndex: number) {
  return {
    ...organization(id, displayName),
    membership_id: syntheticId(membershipIndex),
    role: 'owner' as const,
    membership_revision: 1,
    membership_created_at: timestamp,
  };
}

function membership(index: number, login = `member-${index}`) {
  return {
    id: syntheticId(index),
    github_login: login,
    display_name: `Member ${index}`,
    role: index === 1 ? ('owner' as const) : ('member' as const),
    revision: 1,
    created_at: timestamp,
    suspended_user: false,
  };
}

function currentUser(platformAdministrator: boolean) {
  return {
    id: syntheticId(9_000),
    github_login: 'mock-user',
    display_name: 'Mock User',
    verified_email_status: 'available',
    invitation_eligible: true,
    organization_access: 'available',
    platform_administrator: platformAdministrator,
  };
}

test('keyboard login completes through the behavioral OAuth fake', async ({ context, page }) => {
  let providerCookieHeader: string | undefined;
  const unsafeOrganizationRequests: string[] = [];
  const unavailableScripts: string[] = [];
  page.on('response', (response) => {
    if (response.status() === 504 && response.request().resourceType() === 'script') {
      unavailableScripts.push(new URL(response.url()).pathname);
    }
  });
  page.on('request', (request) => {
    if (request.url().startsWith(`${providerUrl}/authorize`)) {
      providerCookieHeader = request.headers().cookie;
    }
    const url = new URL(request.url());
    if (
      request.method() !== 'GET' &&
      url.origin === managerUrl &&
      (url.pathname.startsWith('/api/v1/admin/') ||
        url.pathname.startsWith('/api/v1/organizations/'))
    ) {
      expect(request.headers()['x-csrf-token']).toBeTruthy();
      unsafeOrganizationRequests.push(`${request.method()} ${url.pathname}`);
    }
  });

  await page.goto('/login');
  await expect(page.locator('[data-slot="breadcrumb-page"]')).toHaveText('Sign in');
  await expect(page.locator('[data-slot="card"]')).toHaveCount(1);
  const login = page.getByRole('button', { name: 'Continue with GitHub' });
  await expect(login).toHaveAttribute('data-slot', 'button');
  await expect(login).toBeEnabled();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await expect(login).toBeFocused();
  await page.keyboard.press('Enter');

  await expect(page).toHaveURL(/\/no-access$/);
  await expect(page.getByRole('heading', { name: /Your workspace isn’t—yet/ })).toBeVisible();
  await expect(page.getByText('Signed in as @linex-local-user')).toBeVisible();
  await expect(page.locator('[data-slot="card"]')).toHaveCount(1);
  await expect(page.locator('[data-slot="item-group"]')).toBeVisible();
  expect(new URL(page.url()).search).toBe('');
  expect(new URL(page.url()).hash).toBe('');
  expect(providerCookieHeader).toBeUndefined();

  const cookies = await context.cookies(managerUrl);
  const session = cookies.find((cookie) => cookie.name === 'linex_session');
  expect(session).toMatchObject({ httpOnly: true, sameSite: 'Lax', secure: false });
  expect(cookies.some((cookie) => cookie.name.includes('oauth'))).toBe(false);

  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);

  await page.getByRole('link', { name: 'Open platform organization administration' }).click();
  await expect(page).toHaveURL(/\/admin\/organizations$/);
  await expect(page.getByRole('heading', { name: 'Organizations', exact: true })).toBeVisible();
  await expect(page.locator('[data-slot="input"]')).toHaveCount(2);
  await expect(page.locator('[data-slot="breadcrumb"]')).toBeVisible();

  const csrfResponse = page.waitForResponse(
    (response) => response.url() === `${managerUrl}/api/v1/auth/csrf-token`,
  );
  const createForm = page.locator('form').filter({ hasText: 'Create organization' });
  await createForm.getByLabel('Display name').fill('Local Engineering');
  await createForm
    .getByLabel('First Owner’s exact verified email')
    .fill('Local.User@EXAMPLE.invalid');
  await createForm.getByRole('button', { name: 'Create organization' }).click();
  await expect(page.getByText(/Created Local Engineering with @linex-local-user/)).toBeVisible();

  await createForm.getByLabel('Display name').fill('Second Workspace');
  await createForm
    .getByLabel('First Owner’s exact verified email')
    .fill('local.user@example.invalid');
  await createForm.getByRole('button', { name: 'Create organization' }).click();
  await expect(page.getByText(/Created Second Workspace with @linex-local-user/)).toBeVisible();

  const firstOrganization = page
    .locator('[data-slot="item"]')
    .filter({ hasText: 'Local Engineering' });
  await expect(firstOrganization).toHaveAttribute('data-variant', 'outline');
  await firstOrganization.getByRole('link', { name: 'Administer' }).click();
  await expect(page.getByRole('heading', { name: 'State your reason.' })).toBeVisible();
  await expect(page.getByLabel('Reason for organization access')).toHaveAttribute(
    'data-slot',
    'textarea',
  );
  await page.getByLabel('Reason for organization access').fill('E2E lifecycle verification');
  await page.getByRole('button', { name: 'Open audited administration' }).click();
  await expect(page.getByRole('heading', { name: 'Local Engineering' })).toBeVisible();
  await expect(page.locator('[data-slot="breadcrumb-page"]')).toHaveText('Local Engineering');
  await expect(page.getByLabel('Platform administrator context')).toBeVisible();
  await expect(page.locator('[data-slot="table"]')).toBeVisible();
  await page.getByRole('button', { name: 'Suspend organization' }).click();
  await expect(page.locator('[data-slot="alert-dialog-content"]')).toBeVisible();
  await page.locator('[data-slot="alert-dialog-action"]').click();
  await expect(page.getByText(/Local Engineering is now suspended/)).toBeVisible();

  await page.getByRole('link', { name: 'Platform administration' }).click();
  await page.getByRole('link', { name: 'Your organizations' }).click();
  await expect(page.getByRole('heading', { name: 'Your organizations' })).toBeVisible();
  await page.getByRole('link', { name: /Local Engineering/ }).click();
  await expect(
    page.getByRole('heading', { name: 'Local Engineering is unavailable.' }),
  ).toBeVisible();
  await expect(page.getByText(/Your Linex sign-in and access to other active/)).toBeVisible();

  const organizationSwitcher = page.getByLabel('Organization', { exact: true });
  await expect(organizationSwitcher).toHaveAttribute('data-slot', 'native-select');
  await organizationSwitcher.focus();
  await expect(organizationSwitcher).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('heading', { name: 'Second Workspace' })).toBeVisible();
  await expect(page.locator('[data-slot="breadcrumb-page"]')).toHaveText('Second Workspace');
  const projectsLink = page
    .getByRole('navigation', { name: 'Project navigation' })
    .getByRole('link', { name: 'Projects', exact: true });
  await projectsLink.click();
  await page.getByRole('textbox', { name: 'Project name', exact: true }).fill('Browser project');
  await page.getByRole('button', { name: 'Create project', exact: true }).click();
  const projectRow = page.getByRole('row').filter({ hasText: 'Browser project' });
  await expect(projectRow.getByRole('link', { name: /Open Browser project/ })).toBeVisible();
  await page.getByRole('link', { name: 'Organization', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Second Workspace' })).toBeVisible();
  await expect(projectsLink).toBeVisible();
  await expect(page.getByRole('heading', { name: 'No project access yet' })).toHaveCount(0);
  await expect(page.getByLabel('Platform administrator context')).toBeVisible();

  await page.getByRole('button', { name: 'Actions for @linex-local-user' }).click();
  await expect(page.locator('[data-slot="dropdown-menu-content"]')).toBeVisible();
  await page.getByRole('menuitem', { name: 'Make Member' }).click();
  await expect(page.locator('[data-slot="alert-dialog-content"]')).toBeVisible();
  await page.locator('[data-slot="alert-dialog-action"]').click();
  await expect(page.getByRole('alert')).toContainText(
    'An organization must retain at least one Owner.',
  );
  await expect(page.locator('[data-slot="alert-dialog-content"]')).toBeHidden();

  await page.setViewportSize({ width: 375, height: 812 });
  await expect(page.getByRole('heading', { name: 'Second Workspace' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Sign out' })).toBeVisible();
  const workspaceAccessibility = await new AxeBuilder({ page }).analyze();
  expect(workspaceAccessibility.violations).toEqual([]);
  expect(unavailableScripts).toEqual([]);
  expect(unsafeOrganizationRequests.length).toBeGreaterThanOrEqual(4);

  const secondTab = await context.newPage();
  await secondTab.goto('/organizations');
  await expect(secondTab.getByRole('heading', { name: 'Your organizations' })).toBeVisible();

  const logout = page.getByRole('button', { name: 'Sign out' });
  await logout.focus();
  await expect(logout).toBeFocused();
  await page.keyboard.press('Enter');
  const csrfToken = ((await csrfResponse).json() as Promise<{ csrf_token: string }>).then(
    (body) => body.csrf_token,
  );

  await expect(page).toHaveURL(/\/login$/);
  await expect(secondTab).toHaveURL(/\/login$/);
  expect(
    (await context.cookies(managerUrl)).some((cookie) => cookie.name === 'linex_session'),
  ).toBe(false);
  expect(
    await page.evaluate(
      (token) => {
        const persisted = [...Object.values(localStorage), ...Object.values(sessionStorage)];
        return persisted.includes(token);
      },
      await csrfToken,
    ),
  ).toBe(false);
});

test('logout outage stays on the authenticated screen and reports the request ID', async ({
  page,
}) => {
  const csrf = 'c'.repeat(43);
  await page.route(`${managerUrl}/api/v1/me`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({
        id: '01991e31-6b31-7000-8000-000000000214',
        github_login: 'outage-user',
        display_name: 'Outage User',
        verified_email_status: 'available',
        invitation_eligible: true,
        organization_access: 'none',
        platform_administrator: false,
      }),
    });
  });
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({ csrf_token: csrf }),
    });
  });
  await page.route(`${managerUrl}/api/v1/auth/logout`, async (route) => {
    expect(route.request().headers()['x-csrf-token']).toBe(csrf);
    await route.fulfill({
      status: 503,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({
        error: {
          code: 'service_unavailable',
          message: 'stable transport message',
          request_id: '01991e31-6b31-7000-8000-000000000215',
        },
      }),
    });
  });

  await page.goto('/no-access');
  await expect(page.getByText('Signed in as @outage-user')).toBeVisible();
  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page).toHaveURL(/\/no-access$/);
  await expect(page.getByRole('alert')).toContainText(
    'Linex is temporarily unavailable. Your session has not been discarded.',
  );
  await expect(page.getByRole('alert')).toContainText(
    'Request ID: 01991e31-6b31-7000-8000-000000000215',
  );
  await expect(page.getByRole('alert')).not.toContainText('stable transport message');
  expect(
    await page.evaluate((token) => {
      const persisted = [...Object.values(localStorage), ...Object.values(sessionStorage)];
      return persisted.includes(token);
    }, csrf),
  ).toBe(false);
  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);
});

test('missing verified email has a distinct accessible warning', async ({ page }) => {
  await page.route(`${managerUrl}/api/v1/me`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({
        id: '01991e31-6b31-7000-8000-000000000211',
        github_login: 'no-email-user',
        display_name: null,
        verified_email_status: 'missing',
        invitation_eligible: false,
        organization_access: 'none',
        platform_administrator: false,
      }),
    });
  });
  await page.goto('/no-access');
  await expect(page.getByRole('heading', { name: 'No verified GitHub email found' })).toBeVisible();
  await expect(
    page.locator('[data-slot="item"]').filter({ hasText: 'Invitation eligible' }),
  ).toContainText('No');
  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);
});

test('safe API errors show the request ID without reflecting provider detail', async ({ page }) => {
  await page.route(`${managerUrl}/api/v1/auth/github/authorizations`, async (route) => {
    await route.fulfill({
      status: 502,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({
        error: {
          code: 'oauth_provider_unavailable',
          message: 'stable transport message',
          request_id: '01991e31-6b31-7000-8000-000000000212',
        },
      }),
    });
  });
  await page.goto('/login');
  const login = page.getByRole('button', { name: 'Continue with GitHub' });
  await expect(login).toBeEnabled();
  await login.click();
  await expect(page.getByRole('alert')).toContainText('GitHub sign-in is temporarily unavailable');
  await expect(page.getByRole('alert')).toContainText(
    'Request ID: 01991e31-6b31-7000-8000-000000000212',
  );
  await expect(page.getByRole('alert')).not.toContainText('stable transport message');
});

test('verified-primary-email prerequisite has an accessible actionable completion state', async ({
  page,
}) => {
  await page.route(`${managerUrl}/api/v1/auth/github/completion`, async (route) => {
    await route.fulfill({
      status: 403,
      contentType: 'application/json',
      headers: {
        'access-control-allow-credentials': 'true',
        'access-control-allow-origin': uiUrl,
      },
      body: JSON.stringify({
        error: {
          code: 'oauth_email_verification_required',
          message: 'stable transport message',
          request_id: '01991e31-6b31-7000-8000-000000000213',
        },
      }),
    });
  });
  await page.goto('/auth/complete');
  await expect(page.getByRole('alert')).toContainText(
    'Verify your primary email address on GitHub',
  );
  await expect(page.getByRole('alert')).toContainText(
    'Request ID: 01991e31-6b31-7000-8000-000000000213',
  );
  await expect(page.getByRole('alert')).not.toContainText('stable transport message');
  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);
});

test('the selected organization is found after page 100 and duplicate names stay distinguishable', async ({
  page,
}) => {
  const organizations = Array.from({ length: 101 }, (_, index) => {
    const id = syntheticId(10_000 + index);
    const displayName = index >= 99 ? 'Engineering' : `Organization ${index + 1}`;
    return currentOrganization(id, displayName, 20_000 + index);
  });
  const previousId = organizations[99].id;
  const selectedId = organizations[100].id;
  let secondPageRequests = 0;

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(false)));
  await page.route(`${managerUrl}/api/v1/me/organizations*`, async (route) => {
    const cursor = new URL(route.request().url()).searchParams.get('cursor');
    if (cursor) secondPageRequests += 1;
    await fulfillJson(route, {
      items: cursor ? organizations.slice(100) : organizations.slice(0, 100),
      next_cursor: cursor ? null : 'organization-page-two',
    });
  });
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const url = new URL(route.request().url());
    const parts = url.pathname.split('/');
    const id = parts[4];
    const selected = organizations.find((item) => item.id === id);
    if (!selected) throw new Error(`unexpected organization ${id}`);
    if (parts[5] === 'members') {
      await fulfillJson(route, {
        items: [membership(30_000 + organizations.indexOf(selected), `tenant-${id.slice(-4)}`)],
        next_cursor: null,
      });
      return;
    }
    await fulfillJson(route, organization(id, selected.display_name));
  });

  await page.goto(`/organizations/${selectedId}`);
  await expect(page.getByRole('heading', { name: 'Engineering', exact: true })).toBeVisible();
  expect(secondPageRequests).toBe(1);

  const switcher = page.getByLabel('Organization', { exact: true });
  await expect(switcher.getByRole('option')).toHaveCount(101);
  await expect(
    switcher.getByRole('option', {
      name: `Engineering · ${previousId.slice(-8)}`,
      exact: true,
    }),
  ).toHaveCount(1);
  await expect(
    switcher.getByRole('option', {
      name: `Engineering · ${selectedId.slice(-8)}`,
      exact: true,
    }),
  ).toHaveCount(1);

  await switcher.focus();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Tab');
  await expect(page).toHaveURL(new RegExp(`/organizations/${previousId}$`));
  await expect(switcher).toHaveValue(previousId);
  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);
});

test('a delayed tenant response cannot repopulate state after switching organizations', async ({
  page,
}) => {
  const tenantA = currentOrganization(syntheticId(40_001), 'Tenant A', 41_001);
  const tenantB = currentOrganization(syntheticId(40_002), 'Tenant B', 41_002);
  let releaseTenantA = () => {};
  let markTenantAResponseSent = () => {};
  const tenantAGate = new Promise<void>((resolve) => {
    releaseTenantA = resolve;
  });
  const tenantAResponseSent = new Promise<void>((resolve) => {
    markTenantAResponseSent = resolve;
  });

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(false)));
  await page.route(`${managerUrl}/api/v1/me/organizations*`, (route) =>
    fulfillJson(route, { items: [tenantA, tenantB], next_cursor: null }),
  );
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const id = parts[4];
    if (parts[5] === 'members') {
      if (id === tenantA.id) await tenantAGate;
      await fulfillJson(route, {
        items: [
          membership(
            id === tenantA.id ? 42_001 : 42_002,
            id === tenantA.id ? 'tenant-a-member' : 'tenant-b-member',
          ),
        ],
        next_cursor: null,
      });
      if (id === tenantA.id) markTenantAResponseSent();
      return;
    }
    await fulfillJson(route, organization(id, id === tenantA.id ? 'Tenant A' : 'Tenant B'));
  });

  await page.goto(`/organizations/${tenantA.id}`);
  const switcher = page.getByLabel('Organization', { exact: true });
  await expect(switcher).toBeVisible();
  await switcher.selectOption(tenantB.id);
  await expect(page.getByRole('heading', { name: 'Tenant B', exact: true })).toBeVisible();
  await expect(page.getByText('@tenant-b-member', { exact: true })).toBeVisible();

  releaseTenantA();
  await tenantAResponseSent;
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => resolve(null))));
  await expect(page.getByText('@tenant-a-member', { exact: true })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Tenant B', exact: true })).toBeVisible();
});

test('organization setup reports a saved GitHub connection while Plane is still loading', async ({
  page,
}) => {
  const tenant = currentOrganization(syntheticId(43_001), 'Checklist tenant', 43_002);
  let releaseGit = () => {};
  let releasePlane = () => {};
  const githubGate = new Promise<void>((resolve) => {
    releaseGit = resolve;
  });
  const planeGate = new Promise<void>((resolve) => {
    releasePlane = resolve;
  });

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(false)));
  await page.route(`${managerUrl}/api/v1/me/organizations*`, (route) =>
    fulfillJson(route, { items: [tenant], next_cursor: null }),
  );
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname.endsWith('/connections/github')) {
      if (!url.searchParams.has('cursor')) {
        return fulfillJson(route, { items: [], next_cursor: 'github-page-two' });
      }
      await githubGate;
      return fulfillJson(route, {
        items: [{ id: syntheticId(43_003), state: 'active' }],
        next_cursor: null,
      });
    }
    if (url.pathname.endsWith('/connections/plane')) {
      await planeGate;
      return fulfillJson(route, { error: { code: 'service_unavailable' } }, 503);
    }
    if (url.pathname.endsWith('/members'))
      return fulfillJson(route, { items: [], next_cursor: null });
    return fulfillJson(route, organization(tenant.id, tenant.display_name));
  });

  await page.goto(`/organizations/${tenant.id}`);
  const github = page.getByRole('listitem').filter({ hasText: 'Connect GitHub App installations' });
  const plane = page.getByRole('listitem').filter({ hasText: 'Add Plane Cloud connections' });
  await expect(github.getByText('Checking', { exact: true })).toBeVisible();
  await expect(github.getByText('Action needed')).toHaveCount(0);
  releaseGit();
  await expect(github.getByText('Connected', { exact: true })).toBeVisible();
  await expect(
    github.getByText('1 GitHub App installation connected.', { exact: false }),
  ).toBeVisible();
  await expect(plane.getByText('Checking', { exact: true })).toBeVisible();
  releasePlane();
  await expect(plane.getByText('Unavailable', { exact: true })).toBeVisible();
  await expect(github.getByText('Connected', { exact: true })).toBeVisible();
});

test('organization setup ignores provider results from a previous organization', async ({
  page,
}) => {
  const tenantA = currentOrganization(syntheticId(44_001), 'Checklist A', 44_011);
  const tenantB = currentOrganization(syntheticId(44_002), 'Checklist B', 44_012);
  let release = () => {};
  const previous = new Promise<void>((resolve) => {
    release = resolve;
  });

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(false)));
  await page.route(`${managerUrl}/api/v1/me/organizations*`, (route) =>
    fulfillJson(route, { items: [tenantA, tenantB], next_cursor: null }),
  );
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const tenant = parts[4] === tenantA.id ? tenantA : tenantB;
    if (parts[5] === 'connections') {
      if (tenant === tenantA) await previous;
      const verified = { id: syntheticId(44_003), state: 'active', health: 'healthy' };
      return fulfillJson(route, { items: tenant === tenantA ? [verified] : [], next_cursor: null });
    }
    if (parts[5] === 'members') return fulfillJson(route, { items: [], next_cursor: null });
    return fulfillJson(route, organization(tenant.id, tenant.display_name));
  });

  await page.goto(`/organizations/${tenantA.id}`);
  const github = page.getByRole('listitem').filter({ hasText: 'Connect GitHub App installations' });
  const plane = page.getByRole('listitem').filter({ hasText: 'Add Plane Cloud connections' });
  await expect(github.getByText('Checking', { exact: true })).toBeVisible();
  await page.getByLabel('Organization', { exact: true }).selectOption(tenantB.id);
  await expect(
    page.getByRole('heading', { name: tenantB.display_name, exact: true }),
  ).toBeVisible();
  await expect(github.getByText('Action needed', { exact: true })).toBeVisible();
  await expect(plane.getByText('Action needed', { exact: true })).toBeVisible();
  const delayed = Promise.all(
    ['github', 'plane'].map((provider) =>
      page.waitForResponse((response) =>
        new URL(response.url()).pathname.endsWith(`/${tenantA.id}/connections/${provider}`),
      ),
    ),
  );
  release();
  await Promise.all((await delayed).map((response) => response.finished()));
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => resolve(null))));
  await expect(github.getByText('Connected', { exact: true })).toHaveCount(0);
  await expect(plane.getByText('Connected', { exact: true })).toHaveCount(0);
});

test('a delayed owner mutation cannot overwrite a newly selected tenant', async ({ page }) => {
  const tenantA = currentOrganization(syntheticId(45_001), 'Owner Tenant A', 46_001);
  const tenantB = currentOrganization(syntheticId(45_002), 'Owner Tenant B', 46_002);
  let releaseRename = () => {};
  let markRenameStarted = () => {};
  let markRenameResponseSent = () => {};
  const renameGate = new Promise<void>((resolve) => {
    releaseRename = resolve;
  });
  const renameStarted = new Promise<void>((resolve) => {
    markRenameStarted = resolve;
  });
  const renameResponseSent = new Promise<void>((resolve) => {
    markRenameResponseSent = resolve;
  });

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(false)));
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, (route) =>
    fulfillJson(route, { csrf_token: 'e'.repeat(43) }),
  );
  await page.route(`${managerUrl}/api/v1/me/organizations*`, (route) =>
    fulfillJson(route, { items: [tenantA, tenantB], next_cursor: null }),
  );
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const request = route.request();
    const parts = new URL(request.url()).pathname.split('/');
    const id = parts[4];
    if (parts[5] === 'members') {
      await fulfillJson(route, {
        items: [membership(id === tenantA.id ? 47_001 : 47_002)],
        next_cursor: null,
      });
      return;
    }
    if (request.method() === 'PATCH' && id === tenantA.id) {
      markRenameStarted();
      await renameGate;
      await fulfillJson(route, {
        ...organization(tenantA.id, 'Owner Tenant A renamed'),
        revision: 2,
      });
      markRenameResponseSent();
      return;
    }
    await fulfillJson(
      route,
      organization(id, id === tenantA.id ? 'Owner Tenant A' : 'Owner Tenant B'),
    );
  });

  await page.goto(`/organizations/${tenantA.id}`);
  await expect(page.getByRole('heading', { name: 'Owner Tenant A', exact: true })).toBeVisible();
  await page.getByLabel('Display name').fill('Owner Tenant A renamed');
  await page.getByRole('button', { name: 'Save name' }).click();
  await renameStarted;

  await page.getByLabel('Organization', { exact: true }).selectOption(tenantB.id);
  await expect(page.getByRole('heading', { name: 'Owner Tenant B', exact: true })).toBeVisible();

  releaseRename();
  await renameResponseSent;
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => resolve(null))));
  await expect(page.getByLabel('Display name')).toHaveValue('Owner Tenant B');
  await expect(page.getByText('Organization name updated.', { exact: true })).toHaveCount(0);
});

test('a delayed admin mutation cannot overwrite a newly selected tenant', async ({ page }) => {
  const tenantAId = syntheticId(50_001);
  const tenantBId = syntheticId(50_002);
  let releaseRename = () => {};
  let markRenameStarted = () => {};
  let markRenameResponseSent = () => {};
  const renameGate = new Promise<void>((resolve) => {
    releaseRename = resolve;
  });
  const renameStarted = new Promise<void>((resolve) => {
    markRenameStarted = resolve;
  });
  const renameResponseSent = new Promise<void>((resolve) => {
    markRenameResponseSent = resolve;
  });

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(true)));
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, (route) =>
    fulfillJson(route, { csrf_token: 'c'.repeat(43) }),
  );
  await page.route(`${managerUrl}/api/v1/admin/organizations/**`, async (route) => {
    const request = route.request();
    const parts = new URL(request.url()).pathname.split('/');
    const id = parts[5];
    if (parts[6] === 'members') {
      await fulfillJson(route, {
        items: [
          {
            ...membership(id === tenantAId ? 51_001 : 51_002),
            user_id: syntheticId(id === tenantAId ? 52_001 : 52_002),
          },
        ],
        next_cursor: null,
      });
      return;
    }
    if (request.method() === 'PATCH' && id === tenantAId) {
      markRenameStarted();
      await renameGate;
      await fulfillJson(route, { ...organization(tenantAId, 'Tenant A renamed'), revision: 2 });
      markRenameResponseSent();
      return;
    }
    await fulfillJson(route, organization(id, id === tenantAId ? 'Tenant A' : 'Tenant B'));
  });

  await page.goto(`/admin/organizations/${tenantAId}`);
  await page.getByLabel('Reason for organization access').fill('Delayed response verification');
  await page.getByRole('button', { name: 'Open audited administration' }).click();
  await expect(page.getByRole('heading', { name: 'Tenant A', exact: true })).toBeVisible();
  await page.getByLabel('Display name').fill('Tenant A renamed');
  await page.getByRole('button', { name: 'Save name' }).click();
  await renameStarted;

  await page.goto(`/admin/organizations/${tenantBId}`);
  await page.getByLabel('Reason for organization access').fill('New tenant verification');
  await page.getByRole('button', { name: 'Open audited administration' }).click();
  await expect(page.getByRole('heading', { name: 'Tenant B', exact: true })).toBeVisible();

  releaseRename();
  await renameResponseSent;
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => resolve(null))));
  await expect(page.getByLabel('Display name')).toHaveValue('Tenant B');
  await expect(page.getByText('Organization name updated and audited.')).toHaveCount(0);
});

test('creates on incomplete keyset pages reload before load-more across member and admin lists', async ({
  page,
}) => {
  const tenantId = syntheticId(60_001);
  const tenant = currentOrganization(tenantId, 'Paged Tenant', 60_002);
  const firstMembers = Array.from({ length: 100 }, (_, index) => membership(61_000 + index));
  const newMember = membership(61_100, 'member-after-cursor');
  const firstOrganizations = Array.from({ length: 100 }, (_, index) =>
    organization(syntheticId(62_000 + index), `Platform organization ${index + 1}`),
  );
  const newOrganization = organization(syntheticId(62_100), 'Organization after cursor');
  let memberCreated = false;
  let adminMemberCreated = false;
  let organizationCreated = false;
  let ownerFirstPageLoads = 0;
  let adminFirstPageLoads = 0;
  let organizationFirstPageLoads = 0;

  await page.route(`${managerUrl}/api/v1/me`, (route) => fulfillJson(route, currentUser(true)));
  await page.route(`${managerUrl}/api/v1/auth/csrf-token`, (route) =>
    fulfillJson(route, { csrf_token: 'd'.repeat(43) }),
  );
  await page.route(`${managerUrl}/api/v1/me/organizations*`, (route) =>
    fulfillJson(route, { items: [tenant], next_cursor: null }),
  );
  await page.route(`${managerUrl}/api/v1/organizations/**`, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname.endsWith('/members')) {
      if (request.method() === 'POST') {
        memberCreated = true;
        await fulfillJson(route, newMember, 201);
        return;
      }
      if (url.searchParams.has('cursor')) {
        await fulfillJson(route, { items: memberCreated ? [newMember] : [], next_cursor: null });
      } else {
        ownerFirstPageLoads += 1;
        await fulfillJson(route, { items: firstMembers, next_cursor: 'member-page-two' });
      }
      return;
    }
    await fulfillJson(route, organization(tenantId, 'Paged Tenant'));
  });
  await page.route(`${managerUrl}/api/v1/admin/organizations*`, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (request.method() === 'POST') {
      organizationCreated = true;
      await fulfillJson(
        route,
        {
          organization: newOrganization,
          first_owner: { ...membership(63_001), user_id: syntheticId(63_002) },
        },
        201,
      );
      return;
    }
    if (url.searchParams.has('cursor')) {
      await fulfillJson(route, {
        items: organizationCreated ? [newOrganization] : [],
        next_cursor: null,
      });
    } else {
      organizationFirstPageLoads += 1;
      await fulfillJson(route, {
        items: firstOrganizations,
        next_cursor: 'admin-organization-page-two',
      });
    }
  });
  await page.route(`${managerUrl}/api/v1/admin/organizations/**`, async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname.endsWith('/members')) {
      if (request.method() === 'POST') {
        adminMemberCreated = true;
        await fulfillJson(route, { ...newMember, user_id: syntheticId(64_001) }, 201);
        return;
      }
      if (url.searchParams.has('cursor')) {
        await fulfillJson(route, {
          items: adminMemberCreated ? [{ ...newMember, user_id: syntheticId(64_001) }] : [],
          next_cursor: null,
        });
      } else {
        adminFirstPageLoads += 1;
        await fulfillJson(route, {
          items: firstMembers.map((item, index) => ({
            ...item,
            user_id: syntheticId(64_100 + index),
          })),
          next_cursor: 'admin-member-page-two',
        });
      }
      return;
    }
    await fulfillJson(route, organization(tenantId, 'Paged Tenant'));
  });

  await page.goto(`/organizations/${tenantId}`);
  await expect(page.locator('tbody tr')).toHaveCount(100);
  await page.getByLabel('Exact verified email').fill('new-member@example.invalid');
  await page.getByRole('button', { name: 'Add account' }).click();
  await expect(page.getByText('Added @member-after-cursor.')).toBeVisible();
  expect(ownerFirstPageLoads).toBe(2);
  await expect(page.locator('tbody tr')).toHaveCount(100);
  await page.getByRole('button', { name: 'Load more members' }).click();
  await expect(page.locator('tbody tr')).toHaveCount(101);
  await expect(page.getByText('@member-after-cursor', { exact: true })).toHaveCount(1);

  await page.goto('/admin/organizations');
  await expect(page.getByRole('link', { name: 'Administer' })).toHaveCount(100);
  const createForm = page.locator('form').filter({ hasText: 'Create organization' });
  await createForm.getByLabel('Display name').fill('Organization after cursor');
  await createForm.getByLabel('First Owner’s exact verified email').fill('owner@example.invalid');
  await createForm.getByRole('button', { name: 'Create organization' }).click();
  await expect(page.getByText(/Created Organization after cursor with/)).toBeVisible();
  expect(organizationFirstPageLoads).toBe(2);
  await expect(page.getByRole('link', { name: 'Administer' })).toHaveCount(100);
  await page.getByRole('button', { name: 'Load more organizations' }).click();
  await expect(page.getByRole('link', { name: 'Administer' })).toHaveCount(101);
  await expect(
    page.locator('[data-slot="item"]').filter({ hasText: 'Organization after cursor' }),
  ).toHaveCount(1);

  await page.goto(`/admin/organizations/${tenantId}`);
  await page.getByLabel('Reason for organization access').fill('Paged administration verification');
  await page.getByRole('button', { name: 'Open audited administration' }).click();
  await expect(page.locator('tbody tr')).toHaveCount(100);
  await page.getByLabel('Exact verified email').fill('admin-member@example.invalid');
  await page.getByRole('button', { name: 'Add account' }).click();
  await expect(page.getByText('Added @member-after-cursor.')).toBeVisible();
  expect(adminFirstPageLoads).toBe(2);
  await expect(page.locator('tbody tr')).toHaveCount(100);
  await page.getByRole('button', { name: 'Load more members' }).click();
  await expect(page.locator('tbody tr')).toHaveCount(101);
  await expect(page.getByText('@member-after-cursor', { exact: true })).toHaveCount(1);
});
