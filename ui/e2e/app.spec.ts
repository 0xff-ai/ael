import { expect, type Page, test } from '@playwright/test';

function trackErrors(page: Page) {
  const errors: string[] = [];
  page.on('pageerror', (err) => errors.push(`pageerror: ${err.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(`console.error: ${msg.text()}`);
  });
  return () => expect(errors, errors.join('\n')).toEqual([]);
}

test('core perspectives load live data with zero browser errors', async ({ page }) => {
  const assertNoErrors = trackErrors(page);

  await page.goto('/w/self?theme=light');
  // A workspace opens on its System Map, the first perspective.
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page.getByRole('region', { name: 'System graph' })).toBeVisible();

  const perspectives = page.getByRole('navigation', { name: 'Perspectives' });
  await expect(perspectives.getByRole('link').first()).toHaveText('System map');

  const mapResponse = page.waitForResponse('**/api/w/self/map');
  await perspectives.getByRole('link', { name: 'Overview', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=overview/);
  expect((await mapResponse).ok()).toBe(true);
  await expect(page.getByRole('heading', { level: 1, name: 'System' })).toBeVisible();

  await perspectives.getByRole('link', { name: 'Document', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=read/);
  await expect(page.getByTestId('document')).toBeVisible();

  await perspectives.getByRole('link', { name: 'System map', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page.getByRole('region', { name: 'System graph' })).toBeVisible();

  await perspectives.getByRole('link', { name: 'Health check', exact: true }).click();
  await expect(page).toHaveURL(/\/w\/self\/check/);
  await expect(page.getByTestId('document')).toBeVisible();

  await perspectives.getByRole('link', { name: 'Revision diff', exact: true }).click();
  await expect(page).toHaveURL(/\/w\/self\/change/);
  await expect(page.getByTestId('document')).toBeVisible();

  await perspectives.getByRole('link', { name: '.ael', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=spec/);

  assertNoErrors();
});

test('file edit contracts load for existing and prospective files', async ({ page }) => {
  const assertNoErrors = trackErrors(page);
  const contract = page.getByTestId('edit-contract');

  const existing = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-model/src/lib.rs');
  expect((await existing).ok()).toBe(true);
  await expect(contract).toBeVisible();
  await expect(
    contract.getByRole('link', { name: 'AEL Model', exact: true }).first(),
  ).toBeVisible();

  const prospective = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-model/src/new_prospective.rs');
  expect((await prospective).ok()).toBe(true);
  await expect(contract.getByText('Prospective', { exact: true })).toBeVisible();

  assertNoErrors();
});

test('jump palette opens entity pages and mobile shell navigates cleanly', async ({ page }) => {
  const assertNoErrors = trackErrors(page);

  await page.goto('/w/self?theme=light');
  await page.getByRole('button', { name: 'Jump', exact: true }).click();
  const field = page.getByRole('combobox', { name: 'Jump' });
  await expect(field).toBeFocused();
  await field.pressSequentially('run check');
  await field.press('ControlOrMeta+Enter');
  await expect(page).toHaveURL(/\/w\/self\/e\/operation\.ael_engine%3A%3Arun_check(\?|$)/);
  await expect(
    page.getByTestId('document').getByRole('heading', { level: 1, name: 'Run check' }),
  ).toBeVisible();

  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/w/self?view=overview');
  await expect(page.getByRole('button', { name: 'Open explorer' })).toBeVisible();
  const scanResponse = page.waitForResponse('**/api/w/self/scan');
  await page.getByTestId('document').getByText('Repository scan', { exact: true }).click();
  expect((await scanResponse).ok()).toBe(true);
  await expect(
    page.getByTestId('document').getByRole('heading', { name: 'Neutral one-way edges' }),
  ).toBeVisible();

  assertNoErrors();
});
