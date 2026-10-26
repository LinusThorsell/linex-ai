import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator } from '@playwright/test';
import { randomUUID } from 'node:crypto';

const managerUrl = process.env.LINEX_E2E_MANAGER_URL ?? 'http://127.0.0.1:8080';
const syntheticKey = 'synthetic-plane-live-browser-canary';

async function checkWorkspaceValidation(input: Locator) {
  for (const [value, valid] of [
    ['a', true],
    ['team-123', true],
    ['team--alpha', true],
    ['INVALID_SLUG', false],
    ['-team', false],
    ['team-', false],
    ['team/path', false],
    ['team name', false],
  ] as const) {
    await input.fill(value);
    expect(
      await input.evaluate((element: HTMLInputElement) => element.checkValidity()),
      `workspace validity for ${value}`,
    ).toBe(valid);
  }
  await input.fill('browser-qa');
}

test('real Manager connection create/remove, native validation, mobile banner and favicon', async ({
  page,
}) => {
  // Deliberately no route interception: this must cross the real session, CSRF,
  // authorization, encryption and PostgreSQL boundaries. No Plane call is made.
  test.setTimeout(60_000);
  const errors: string[] = [];
  const organizationName = `Plane browser regression ${randomUUID().slice(0, 8)}`;
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(message.text());
  });

  const loginResponse = await page.goto('/login');
  expect(loginResponse?.headers()['permissions-policy']).toContain('web-share=()');
  const iconUrl = await page.locator('link[rel="icon"]').getAttribute('href');
  expect(iconUrl).toBeTruthy();
  const icon = await page.request.get(new URL(iconUrl!, page.url()).href);
  expect(icon.status()).toBe(200);
  expect(icon.headers()['content-type']).toContain('image/svg+xml');

  await page.getByRole('button', { name: 'Continue with GitHub' }).click();
  await expect(page).toHaveURL(/\/(organizations|no-access)$/);
  await page.goto('/admin/organizations');
  const form = page.locator('form').filter({ hasText: 'Create organization' });
  await form.getByLabel('Display name', { exact: true }).fill(organizationName);
  await form.getByLabel('First Owner’s exact verified email').fill('local.user@example.invalid');
  await form.getByRole('button', { name: 'Create organization', exact: true }).click();
  await expect(
    page.getByText(`Created ${organizationName} with @linex-local-user as its first Owner.`),
  ).toBeVisible();
  await page.getByRole('link', { name: 'Your organizations', exact: true }).click();
  await page.getByRole('link', { name: `Open ${organizationName}`, exact: true }).click();
  await page.getByRole('link', { name: 'Plane connections', exact: true }).click();
  await expect(page.getByText('No Plane connections', { exact: true })).toBeVisible();

  await checkWorkspaceValidation(page.getByLabel('Workspace slug', { exact: true }));
  await page.getByLabel('Connection name').fill('Browser Plane connection');
  await page.getByLabel('Plane API key').fill(syntheticKey);
  await page.getByRole('button', { name: 'Add connection', exact: true }).click();
  await expect(
    page.getByText('Plane connection added. Test it to confirm workspace access.'),
  ).toBeVisible();
  await expect(page.getByLabel('Plane API key')).toHaveValue('');
  await page.reload();
  const selector = page.getByLabel('Inspect connection');
  await expect(selector.getByRole('option')).toHaveCount(2);
  await selector.selectOption({ index: 1 });
  await expect(page.getByRole('button', { name: 'Remove connection', exact: true })).toBeEnabled();
  await checkWorkspaceValidation(page.getByLabel('Workspace to check', { exact: true }));

  const banner = page.getByRole('status', { name: 'Platform administrator context' });
  for (const width of [320, 390, 768, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    await banner.scrollIntoViewIfNeeded();
    // Read all boxes in one frame: resizing can scroll a focused input into
    // view between separate Playwright boundingBox calls.
    const layout = await banner.evaluate((element) => ({
      title: element.querySelector('[data-slot="alert-title"]')!.getBoundingClientRect().toJSON(),
      action: element.querySelector('[data-slot="alert-action"]')!.getBoundingClientRect().toJSON(),
      description: element
        .querySelector('[data-slot="alert-description"]')!
        .getBoundingClientRect()
        .toJSON(),
      scrollWidth: document.documentElement.scrollWidth,
    }));
    expect(layout.action.y).toBeGreaterThanOrEqual(layout.title.bottom);
    expect(layout.action.y).toBeGreaterThanOrEqual(layout.description.bottom);
    expect(layout.scrollWidth).toBeLessThanOrEqual(width);
  }
  await page.setViewportSize({ width: 390, height: 844 });
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);

  const remove = page.getByRole('button', { name: 'Remove connection', exact: true });
  await remove.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.getByRole('button', { name: 'Keep connection', exact: true }).click();
  await expect(remove).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.getByRole('alertdialog').evaluate(async (dialog) => {
    await Promise.all(
      dialog.getAnimations({ subtree: true }).map((animation) => animation.finished),
    );
  });
  expect((await new AxeBuilder({ page }).analyze()).violations).toEqual([]);

  const deleted = page.waitForResponse(
    (response) =>
      response.request().method() === 'DELETE' &&
      response.url().startsWith(`${managerUrl}/api/v1/organizations/`),
  );
  await page.getByRole('button', { name: 'Remove Plane connection', exact: true }).focus();
  await page.keyboard.press('Enter');
  const response = await deleted;
  expect(response.request().headers()['content-type']).toBe('application/json');
  expect(response.request().headers()['x-csrf-token']).toBeTruthy();
  expect(response.request().headers()['if-match']).toBe('"rev-1"');
  expect(response.status()).toBe(204);
  await expect(page.getByText('Plane connection removed. New use has stopped.')).toBeVisible();
  await expect(page.getByLabel('Connection name')).toBeFocused();
  await page.reload();
  await expect(page.getByText('No Plane connections', { exact: true })).toBeVisible();
  expect(await page.locator('body').innerText()).not.toContain(syntheticKey);
  expect(
    await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage })),
  ).not.toContain(syntheticKey);
  expect(errors).toEqual([]);
});
