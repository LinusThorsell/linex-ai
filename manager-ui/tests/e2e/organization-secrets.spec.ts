import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page, type Route } from '@playwright/test';

const manager = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const ui = process.env.LINEX_E2E_UI_URL ?? 'http://127.0.0.1:5173';
const org = '01991e31-6b31-7000-8000-000000000091';
const other = '01991e31-6b31-7000-8000-000000000092';
const secretId = '01991e31-6b31-7000-8000-000000000093';
const versionId = '01991e31-6b31-7000-8000-000000000094';
const canary = 'synthetic-browser-only-environment-value';
const date = '2026-12-14T12:00:00Z';
const path = (tenant = org) => `/organizations/${tenant}/secrets`;
const api = (tenant = org) => `${manager}/api/v1${path(tenant)}`;
const metadata = {
  id: secretId,
  display_name: 'Deployment integration',
  kind: 'agent_environment',
  revision: 1,
  created_at: date,
  removed_at: null,
  current_version_id: versionId,
};

async function json(route: Route, data: unknown, status = 200) {
  await route.fulfill({
    status,
    contentType: 'application/json',
    headers: {
      'access-control-allow-origin': ui,
      'access-control-allow-credentials': 'true',
      'access-control-allow-methods': 'GET, PATCH, POST, DELETE, OPTIONS',
      'access-control-allow-headers': 'Content-Type, X-CSRF-Token, If-Match, Idempotency-Key',
    },
    body: status === 204 ? undefined : JSON.stringify(data),
  });
}

async function setup(page: Page) {
  await page.route(`${manager}/api/v1/**`, (route) => {
    if (route.request().method() === 'OPTIONS') return json(route, null, 204);
    const pathname = new URL(route.request().url()).pathname;
    if (pathname === '/api/v1/auth/csrf-token') return json(route, { csrf_token: 'c'.repeat(43) });
    if (pathname === '/api/v1/me/organizations')
      return json(route, {
        items: [
          { id: org, role: 'owner', state: 'active', display_name: 'First organization' },
          { id: other, role: 'owner', state: 'active', display_name: 'Second organization' },
        ],
        next_cursor: null,
      });
    if (pathname.endsWith('/secrets')) return json(route, { items: [], next_cursor: null });
    return json(route, { error: { code: 'not_found' } }, 404);
  });
}

test('write-only secret creation works by keyboard and renders accessible metadata', async ({
  page,
}) => {
  await setup(page);
  let created = false;
  await page.route(api(), async (route) => {
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({
        display_name: metadata.display_name,
        value: { kind: 'agent_environment', value: canary },
      });
      expect(route.request().headers()['idempotency-key']).toBeTruthy();
      created = true;
      return json(route, metadata, 201);
    }
    if (route.request().method() === 'GET')
      return json(route, { items: created ? [metadata] : [], next_cursor: null });
    return route.fallback();
  });
  await page.goto(path());
  await page.getByRole('button', { name: 'Add secret' }).press('Enter');
  await page.getByLabel('Display name', { exact: true }).fill(metadata.display_name);
  await page.getByLabel('Environment value', { exact: true }).fill(canary);
  await page.getByRole('button', { name: 'Save value' }).press('Enter');
  await expect(
    page.getByRole('heading', { name: new RegExp(metadata.display_name) }),
  ).toBeVisible();
  await expect(page.getByLabel('Environment value', { exact: true })).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText(canary);
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
    canary,
  );
  const accessibility = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag22aa'])
    .analyze();
  expect(accessibility.violations).toEqual([]);
});

test('delayed registry reads and writes stay scoped when switching organizations', async ({
  page,
}) => {
  await setup(page);
  let releaseRead!: () => void;
  let releaseWrite!: () => void;
  const delayedRead = new Promise<void>((resolve) => {
    releaseRead = resolve;
  });
  const delayedWrite = new Promise<void>((resolve) => {
    releaseWrite = resolve;
  });
  const registry = new URL(api());
  await page.route(
    (url) => url.origin === registry.origin && url.pathname === registry.pathname,
    async (route) => {
      if (route.request().method() === 'POST') {
        await delayedWrite;
        return json(route, metadata, 201);
      }
      if (route.request().method() === 'GET') {
        if (!new URL(route.request().url()).searchParams.has('cursor'))
          return json(route, { items: [metadata], next_cursor: 'next' });
        await delayedRead;
        return json(route, {
          items: [{ ...metadata, display_name: 'Late first-tenant metadata' }],
          next_cursor: null,
        });
      }
      return route.fallback();
    },
  );
  await page.goto(path());
  const switcher = page.getByRole('combobox', { name: 'Organization', exact: true });
  const oldRead = page.waitForRequest((request) => request.url().startsWith(api() + '?cursor='));
  const readResponse = page.waitForResponse((response) =>
    response.url().startsWith(api() + '?cursor='),
  );
  await page.getByRole('button', { name: 'Load more secrets' }).click();
  await oldRead;
  await switcher.selectOption(other);
  await expect(page).toHaveURL(new RegExp(other));
  await expect(page.getByText('No secrets have been created.')).toBeVisible();
  releaseRead();
  await (await readResponse).finished();
  await expect(page.getByText('Late first-tenant metadata')).toHaveCount(0);
  await switcher.selectOption(org);
  await expect(page).toHaveURL(new RegExp(org));
  await page.getByRole('button', { name: 'Add secret' }).click();
  await page.getByLabel('Display name', { exact: true }).fill('Another secret');
  await page.getByLabel('Environment value', { exact: true }).fill(canary);
  const oldWrite = page.waitForRequest(
    (request) => request.url() === api() && request.method() === 'POST',
  );
  const writeResponse = page.waitForResponse(
    (response) => response.url() === api() && response.request().method() === 'POST',
  );
  await page.getByRole('button', { name: 'Save value' }).click();
  await oldWrite;
  await switcher.selectOption(other);
  await expect(page).toHaveURL(new RegExp(other));
  releaseWrite();
  await (await writeResponse).finished();
  await expect(page.getByText('No secrets have been created.')).toBeVisible();
  await expect(page.getByText('Secret saved.', { exact: true })).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText(canary);
});

test('OCI checks require explicit scope and discard delayed results after a tenant switch', async ({
  page,
}) => {
  await setup(page);
  const registry = { ...metadata, kind: 'oci_registry' };
  const path = `${api()}/${secretId}/versions/${versionId}/test`;
  let checks = 0;
  let release!: () => void;
  let finished!: () => void;
  const paused = new Promise<void>((resolve) => {
    release = resolve;
  });
  const replySent = new Promise<void>((resolve) => {
    finished = resolve;
  });
  await page.route(api(), (route) => {
    if (route.request().method() === 'GET')
      return json(route, { items: [registry], next_cursor: null });
    return route.fallback();
  });
  await page.route(path, async (route) => {
    if (route.request().method() !== 'POST') return route.fallback();
    checks += 1;
    expect(route.request().headers()['if-match']).toBe('"rev-1"');
    expect(route.request().postDataJSON()).toEqual({
      hostname: 'registry.acme.com',
      repository: 'team/private',
    });
    if (checks === 2) await paused;
    await json(route, {
      version_id: versionId,
      hostname: 'registry.acme.com',
      repository: 'team/private',
      health: checks === 2 ? 'denied' : 'healthy',
      checked_at: date,
    });
    if (checks === 2) finished();
  });

  await page.goto(`/organizations/${org}/secrets`);
  await page
    .getByRole('button', { name: /Check credential for Deployment integration/ })
    .press('Enter');
  expect(checks).toBe(0);
  await expect(page.getByLabel('Registry hostname', { exact: true })).toBeFocused();
  await page.keyboard.type('registry.acme.com');
  await page.keyboard.press('Tab');
  await expect(page.getByLabel('Registry repository', { exact: true })).toBeFocused();
  await page.keyboard.type('team/private');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Run check' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(
    page.getByText('Authenticated repository read succeeded.', { exact: false }),
  ).toBeVisible();
  expect(checks).toBe(1);
  const accessibility = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag22aa'])
    .analyze();
  expect(accessibility.violations).toEqual([]);

  const delayed = page.waitForRequest(
    (request) => request.url() === path && request.method() === 'POST',
  );
  await page.getByRole('button', { name: 'Run check' }).press('Enter');
  await delayed;
  await page.getByRole('combobox', { name: 'Organization', exact: true }).selectOption(other);
  await expect(page.getByText('No secrets have been created.')).toBeVisible();
  release();
  await replySent;
  await expect(page.getByText('The registry denied the credential.')).toHaveCount(0);
  await expect(page.getByLabel('Registry hostname')).toHaveCount(0);
});
