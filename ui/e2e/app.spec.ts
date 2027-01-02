import type { Page } from '@playwright/test';
import { expect, test } from '@playwright/test';
import { stateSpec } from './report.ts';

function trackErrors(page: Page) {
  const errors: string[] = [];
  page.on('pageerror', (err) => errors.push(`pageerror: ${err.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') {
      errors.push(`console.error: ${msg.text()}`);
    }
  });
  return () => expect(errors, errors.join('\n')).toEqual([]);
}

test('core perspectives load live data with zero browser errors', async ({ page }) => {
  const assertNoErrors = trackErrors(page);

  const mapResponse = page.waitForResponse('**/api/w/self/map');
  await page.goto('/w/self?theme=light');
  expect((await mapResponse).ok()).toBe(true);
  // A workspace opens on its System Map, the first perspective.
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page.getByRole('region', { name: 'System graph' })).toBeVisible();

  const perspectives = page.getByRole('navigation', { name: 'Perspectives' });
  await expect(perspectives.getByRole('link').first()).toHaveAttribute('aria-current', 'page');

  await perspectives.getByRole('link', { name: 'Overview', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=overview/);
  await expect(page.getByTestId('system-map')).toBeVisible();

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
  // The component whose globs hold both files.
  const owner = page.getByTestId('edit-contract').locator('a[data-ref="component.ael_model"]');

  const existing = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-model/src/lib.rs');
  expect((await (await existing).json()).items[0].contract.exists).toBe(true);
  await expect(owner.first()).toBeVisible();

  const prospective = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-model/src/new_prospective.rs');
  expect((await (await prospective).json()).items[0].contract.exists).toBe(false);
  await expect(owner.first()).toBeVisible();

  assertNoErrors();
});

test('jump palette opens entity pages and mobile shell navigates cleanly', async ({ page }) => {
  const assertNoErrors = trackErrors(page);

  await page.goto('/w/self?theme=light');
  await page.getByRole('button', { name: 'Jump', exact: true }).click();
  const field = page.getByRole('combobox', { name: 'Jump' });
  await expect(field).toBeFocused();
  await field.pressSequentially('run_check');
  await field.press('ControlOrMeta+Enter');
  await expect(page).toHaveURL(/\/w\/self\/e\/operation\.run_check(\?|$)/);
  await expect(
    page.locator('[data-entity-key="operation.run_check"]').getByRole('heading', { level: 1 }),
  ).toBeVisible();

  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/w/self?view=overview');
  await expect(page.getByRole('button', { name: 'Open explorer' })).toBeVisible();
  const scanResponse = page.waitForResponse('**/api/w/self/scan');
  await page.getByTestId('repository-scan').click();
  const scan = await (await scanResponse).json();
  await expect(
    page
      .getByTestId('document')
      .getByRole('listitem')
      .filter({ hasText: scan.groups.items[0].group })
      .first(),
  ).toBeVisible();

  assertNoErrors();
});

test('a state says what its phases mean, under the rail and on each station', async ({ page }) => {
  const assertNoErrors = trackErrors(page);
  // The rail needs a wide column beside the docked source pane.
  await page.setViewportSize({ width: 1900, height: 900 });
  await page.goto('/w/stripe/e/state.payment_intent?theme=light');
  const { phases = [] } = await stateSpec(page, 'stripe', 'payment_intent');
  const explained = phases.find((phase) => phase.statement !== undefined);
  if (explained?.statement === undefined) {
    throw new Error('No phase has a statement');
  }
  const statement = page.getByText(explained.statement, { exact: true });
  await expect(statement).toHaveCount(1);
  await expect(statement).toBeVisible();

  await page.getByRole('button', { name: explained.name, exact: true }).hover();
  await expect(statement).toHaveCount(2);
  // A phase without a statement has nothing to peek.
  expect(phases.some((phase) => phase.statement === undefined)).toBe(true);
  for (const { name, statement: phaseStatement } of phases) {
    await expect(page.getByRole('button', { name, exact: true })).toHaveCount(
      phaseStatement === undefined ? 0 : 1,
    );
  }
  assertNoErrors();
});

test("an entity page's bar leads to its neighbours and to its place in the document", async ({
  page,
}) => {
  await page.goto('/w/self/e/component.ael_ast');
  const doc = page.getByTestId('document');
  const next = doc.locator('a[rel="next"]');
  const href = await next.getAttribute('href');
  expect.soft(href).toMatch(/\/w\/self\/e\//);
  await next.click();
  await expect.poll(() => new URL(page.url()).pathname).toBe(href?.split('?')[0]);
  await doc.locator('a[rel="prev"]').click();
  await expect(page).toHaveURL(/\/e\/component\.ael_ast/);
  const place = doc.getByRole('navigation', { name: 'Place in the document' });
  await place.getByRole('link').first().click();
  await expect(page).toHaveURL(/view=read&at=component\.ael_ast/);
  await expect(doc.locator('[data-entity-key="component.ael_ast"]')).toBeInViewport();
});

test('Jump says so when nothing matches', async ({ page }) => {
  await page.goto('/w/redis?view=overview');
  await page.getByRole('button', { name: 'Jump', exact: true }).click();
  const field = page.getByRole('combobox', { name: 'Jump' });
  const status = page.getByRole('dialog', { name: 'Jump' }).getByRole('status');
  await expect(status).toBeEmpty();
  await field.fill('no such entity');
  await expect(status).not.toBeEmpty();
  await field.fill('persistence');
  await expect(page.getByRole('option').first()).toBeVisible();
  await expect(status).toBeEmpty();
});
