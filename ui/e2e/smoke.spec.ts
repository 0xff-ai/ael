import { expect, test } from '@playwright/test';

test('a Ref peeks on hover', async ({ page }) => {
  await page.goto('/w/self/e/operation.ael_engine::run_check?theme=light');
  const doc = page.getByTestId('document');
  const ref = doc.locator('article a[data-ref]').first();
  const key = await ref.getAttribute('data-ref');
  if (!key) throw new Error('Reference has no entity key');
  await doc.locator(`article a[data-ref="${key}"]`).first().hover();
  await expect(page.locator('.surface-popup')).toContainText(key);
  await page.screenshot({ path: 'e2e/artifacts/ref-peek.png' });
});

test('entity URLs with a dotted key load directly, an unknown path says so', async ({ page }) => {
  await page.goto('/w/self/e/operation.ael_engine::run_check');
  await expect(
    page.getByTestId('document').getByRole('heading', { level: 1, name: 'Run check' }),
  ).toBeVisible();
  await page.goto('/nowhere');
  await expect(page.getByText('Nothing at /nowhere.')).toBeVisible();
  await page.goto('/');
  await expect(page).toHaveURL(/\/w\/self\/?\?view=graph$/);
});
