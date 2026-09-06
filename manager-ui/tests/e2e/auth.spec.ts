import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';

const managerUrl = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const providerUrl = process.env.LINEX_E2E_PROVIDER_URL ?? 'http://github-oauth.localhost:18081';
const uiUrl = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';

test('keyboard login completes through the behavioral OAuth fake', async ({ context, page }) => {
  let providerCookieHeader: string | undefined;
  page.on('request', (request) => {
    if (request.url().startsWith(`${providerUrl}/authorize`)) {
      providerCookieHeader = request.headers().cookie;
    }
  });

  await page.goto('/login');
  const login = page.getByRole('button', { name: 'Continue with GitHub' });
  await expect(login).toBeEnabled();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await expect(login).toBeFocused();
  await page.keyboard.press('Enter');

  await expect(page).toHaveURL(/\/no-access$/);
  await expect(page.getByRole('heading', { name: /Your workspace isn’t—yet/ })).toBeVisible();
  await expect(page.getByText('Signed in as @linex-local-user')).toBeVisible();
  expect(new URL(page.url()).search).toBe('');
  expect(new URL(page.url()).hash).toBe('');
  expect(providerCookieHeader).toBeUndefined();

  const cookies = await context.cookies(managerUrl);
  const session = cookies.find((cookie) => cookie.name === 'linex_session');
  expect(session).toMatchObject({ httpOnly: true, sameSite: 'Lax', secure: false });
  expect(cookies.some((cookie) => cookie.name.includes('oauth'))).toBe(false);

  const accessibility = await new AxeBuilder({ page }).analyze();
  expect(accessibility.violations).toEqual([]);

  const secondTab = await context.newPage();
  await secondTab.goto('/no-access');
  await expect(secondTab.getByText('Signed in as @linex-local-user')).toBeVisible();

  const csrfResponse = page.waitForResponse(
    (response) => response.url() === `${managerUrl}/api/v1/auth/csrf-token`,
  );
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
  await expect(page.getByText('Invitation eligible').locator('..')).toContainText('No');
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
