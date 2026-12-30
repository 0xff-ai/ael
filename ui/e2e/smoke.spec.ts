import { expect, test } from '@playwright/test';
import { guaranteeAnswers } from '../src/ael/body.ts';
import { stateSpec } from './report.ts';

test('a Ref peeks on hover', async ({ page }) => {
  await page.goto('/w/self/e/operation.run_check?theme=light');
  const doc = page.getByTestId('document');
  const ref = doc.locator('article a[data-ref]').first();
  const key = await ref.getAttribute('data-ref');
  if (!key) {
    throw new Error('Reference has no entity key');
  }
  const peek = page.locator(`[data-peek="${key}"]`);
  await expect(peek).toHaveCount(0);
  await doc.locator(`article a[data-ref="${key}"]`).first().hover();
  await expect(peek).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/ref-peek.png' });
});

test('entity URLs with a dotted key load directly, an unknown path says so', async ({ page }) => {
  await page.goto('/w/self/e/operation.run_check');
  await expect(
    page.locator('[data-entity-key="operation.run_check"]').getByRole('heading', { level: 1 }),
  ).toBeVisible();
  await page.goto('/nowhere');
  await expect(page.getByTestId('document')).toContainText('/nowhere');
  await page.goto('/');
  await expect(page).toHaveURL(/\/w\/self\/?\?view=graph$/);
});

test('a state page answers each guarantee beside its name', async ({ page }) => {
  const { guarantees } = await stateSpec(page, 'sqlite', 'page_cache');
  const answers = guaranteeAnswers(guarantees);
  expect(answers.length).toBeGreaterThan(0);
  await page.goto('/w/sqlite/e/state.page_cache');
  for (const [name, answer] of answers) {
    const term = page
      .getByTestId('document')
      .locator('dt')
      .filter({ hasText: new RegExp(`^${name}$`) });
    const definition = term.locator('xpath=following-sibling::dd[1]');
    await expect(definition).toHaveText(answer.replaceAll('`', ''));
    // The answer gets the wider column.
    const [nameBox, answerBox] = [await term.boundingBox(), await definition.boundingBox()];
    expect(answerBox?.width).toBeGreaterThan(nameBox?.width ?? Number.POSITIVE_INFINITY);
  }
});
