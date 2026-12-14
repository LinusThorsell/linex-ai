import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';

const manager = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const ui = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const org = '01991e31-6b31-7000-8000-000000000091';
const other = '01991e31-6b31-7000-8000-000000000092';
const attemptId = '01991e31-6b31-7000-8000-000000000093';
const date = '2026-12-14T12:00:00Z';
const key = 'synthetic-codex-key-only-once-Z9P1';
const deviceCode = 'DEMO-7318';
const path = (id = org) => `/organizations/${id}/credentials/codex`;
const api = (id = org) => `${manager}/api/v1${path(id)}`;

const empty = { revision: 1, device_login_available: true, credential: null };
const active = {
  revision: 2,
  device_login_available: true,
  credential: { kind: 'api_key', last_four: 'Z9P1', health: 'healthy', checked_at: date },
};
const waiting = {
  id: attemptId,
  expires_at: date,
  state: 'awaiting_user',
  user_code: deviceCode,
  verification_url: 'https://auth.openai.com/codex/device',
};

async function json(route: Route, data: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': ui,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, PATCH, POST, DELETE, OPTIONS',
      'access-control-allow-headers':
        'Content-Type, X-CSRF-Token, If-Match, X-Linex-Admin-Reason, Idempotency-Key',
    },
    body: status === 204 ? undefined : JSON.stringify(data),
  });
}

async function setup(page: Page) {
  await page.route(`${manager}/api/v1/**`, async (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (pathname === '/api/v1/me/organizations') {
      return json(route, {
        items: [
          { id: org, role: 'owner', state: 'active', display_name: 'Engineering' },
          { id: other, role: 'owner', state: 'active', display_name: 'Second organization' },
        ],
        next_cursor: null,
      });
    }
    if (pathname.endsWith('/device-attempts')) return json(route, null);
    if (pathname.endsWith('/credentials/codex')) return json(route, empty);
    return json(route, { error: { code: 'not_found' } }, 404);
  });
}

test('Codex key is cleared on submit and removal is keyboard-confirmed', async ({ page }) => {
  await setup(page);
  let submissions = 0;
  let removals = 0;
  await page.route(api(), async (route) => {
    if (route.request().method() === 'PATCH') {
      submissions += 1;
      expect(route.request().postDataJSON()).toEqual({ api_key: key });
      expect(route.request().headers()['if-match']).toBe('"rev-1"');
      return json(route, active);
    }
    if (route.request().method() === 'DELETE') {
      removals += 1;
      expect(route.request().headers()['if-match']).toBe('"rev-2"');
      return json(route, { ...empty, revision: 3 });
    }
    return route.fallback();
  });
  await page.goto(path());
  const credentialInput = page.getByLabel('API key', { exact: true });
  await credentialInput.fill(key);
  await credentialInput.press('Enter');
  await expect(page.getByText('Z9P1', { exact: true })).toBeVisible();
  expect(submissions).toBe(1);
  await expect(credentialInput).toHaveValue('');
  await expect(page.locator('body')).not.toContainText(key);
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
    key,
  );
  const accessibility = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag22aa'])
    .analyze();
  expect(accessibility.violations).toEqual([]);
  const remove = page.getByRole('button', { name: 'Remove credential', exact: true });
  await remove.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(remove).toBeFocused();
  await page.keyboard.press('Enter');
  await page.getByRole('button', { name: 'Confirm removal' }).press('Enter');
  await expect(page.getByText('No active Codex credential.')).toBeVisible();
  expect(removals).toBe(1);
});

test('Codex device sign-in reconnects, discards the old code and supports restart', async ({
  page,
}) => {
  await setup(page);
  let starts = 0;
  await page.route(`${api()}/device-attempts`, async (route) => {
    if (route.request().method() === 'POST') {
      starts += 1;
      return json(route, { ...waiting, id: other, user_code: 'LAST-1324' }, 202);
    }
    if (route.request().method() === 'GET') return json(route, waiting);
    return route.fallback();
  });
  await page.route(`${api()}/device-attempts/${attemptId}`, (route) =>
    json(route, { ...waiting, state: 'restart_required', user_code: null, verification_url: null }),
  );
  await page.goto(path());
  await expect(page.getByText(deviceCode)).toBeVisible();
  await expect(
    page.getByRole('link', { name: 'Open OpenAI device page (new tab)' }),
  ).toHaveAttribute('href', waiting.verification_url);
  await page.reload();
  await expect(page.getByText(deviceCode)).toBeVisible();
  const restart = page.getByRole('button', { name: 'Restart ChatGPT sign-in' });
  await expect(restart).toBeVisible();
  await expect(page.getByText(deviceCode)).toHaveCount(0);
  await restart.press('Enter');
  await expect(page.getByText('LAST-1324')).toBeVisible();
  expect(starts).toBe(1);
});

test('Codex credential mutations and polls ignore delayed responses after tenant switch', async ({
  page,
}) => {
  await setup(page);
  let allowWrite: () => void = () => undefined;
  let allowPoll: () => void = () => undefined;
  const writeDelay = new Promise<void>((ready) => {
    allowWrite = ready;
  });
  const pollDelay = new Promise<void>((ready) => {
    allowPoll = ready;
  });
  await page.route(`${api()}/device-attempts`, (route) =>
    route.request().method() === 'GET' ? json(route, waiting) : route.fallback(),
  );
  await page.route(`${api()}/device-attempts/${attemptId}`, async (route) => {
    await pollDelay;
    return json(route, { ...waiting, user_code: 'LATE-7913' });
  });
  await page.route(api(), async (route) => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    await writeDelay;
    return json(route, active);
  });
  await page.goto(path());
  await expect(page.getByText(deviceCode)).toBeVisible();
  const pollStarted = page.waitForRequest(`${api()}/device-attempts/${attemptId}`);
  const writeStarted = page.waitForRequest(
    (request) => request.url() === api() && request.method() === 'PATCH',
  );
  await page.getByLabel('API key', { exact: true }).fill(key);
  await page.getByRole('button', { name: 'Connect API key' }).click();
  await Promise.all([pollStarted, writeStarted]);
  await page.getByLabel('Organization', { exact: true }).selectOption(other);
  await expect(page).toHaveURL(new RegExp(other));
  await expect(page.getByText('No active Codex credential.')).toBeVisible();
  const delayed = [
    page.waitForResponse(`${api()}/device-attempts/${attemptId}`),
    page.waitForResponse(
      (response) => response.url() === api() && response.request().method() === 'PATCH',
    ),
  ];
  allowPoll();
  allowWrite();
  await Promise.all(delayed);
  await expect(page.getByText('No active Codex credential.')).toBeVisible();
  await expect(page.getByText('LATE-7913')).toHaveCount(0);
  await expect(page.getByText('Z9P1', { exact: true })).toHaveCount(0);
  await expect(page.getByText('The OpenAI API key is active.')).toHaveCount(0);
});
