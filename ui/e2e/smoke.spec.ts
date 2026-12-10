import { expect, test } from '@playwright/test';

test('the API serves the self graph', async ({ request }) => {
  const [graphRes, mapRes] = await Promise.all([
    request.get('/api/w/self/graph'),
    request.get('/api/w/self/map'),
  ]);
  expect(graphRes.ok()).toBe(true);
  expect(mapRes.ok()).toBe(true);
  const body = await graphRes.json();
  const map = await mapRes.json();
  expect(body.view).toBe('query');
  expect(map.total_entities).toBeGreaterThan(0);
  expect(body.matches).toHaveLength(map.total_entities);
});

test('a Ref peeks on hover', async ({ page }) => {
  await page.goto('/w/self/e/operation.ael_engine::run_check?theme=light');
  const doc = page.getByTestId('document');
  const firstRef = doc.locator('article').getByRole('link').first();
  await firstRef.hover();
  await expect(page.locator('.surface-popup')).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/ref-peek.png' });
});

test('the theme toggle flips data-theme', async ({ page }) => {
  await page.goto('/w/self?view=overview&theme=light');
  const html = page.locator('html');
  await expect(html).toHaveAttribute('data-theme', 'light');
  await page.getByRole('button', { name: 'Switch to dark theme' }).click();
  await expect(html).toHaveAttribute('data-theme', 'dark');
  await expect(page).toHaveURL(/theme=dark/);
  await page.screenshot({ path: 'e2e/artifacts/overview-dark.png', fullPage: true });
  await page.getByRole('button', { name: 'Switch to light theme' }).click();
  await expect(html).toHaveAttribute('data-theme', 'light');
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
