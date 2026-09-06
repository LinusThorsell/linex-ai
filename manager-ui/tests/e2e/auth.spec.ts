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
