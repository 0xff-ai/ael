// What the Workbench shows when a report fails or carries errors.
import type { Page } from '@playwright/test';
import { expect, test } from '@playwright/test';

/** Every request for `report` of the `self` workspace fails with `message`. */
const failReport = (page: Page, report: string, message: string) =>
  page.route(`**/api/w/self/${report}`, (route) =>
    route.fulfill({ status: 500, json: { error: { code: 'internal_error', message } } }),
  );

test('compile errors that read the same are listed each, and leave when they are fixed', async ({
  page,
}) => {
  let errors = ['core.k: bad name', 'core.k: bad name', 'ui.k: bad indent'];
  await page.route('**/api/w/self/graph', async (route) => {
    const json = await (await route.fetch()).json();
    await route.fulfill({ json: { ...json, compile_errors: errors } });
  });
  await page.clock.install();
  await page.goto('/w/self/check');
  const listed = page.getByRole('alert').getByRole('listitem');
  await expect(listed).toHaveText(errors);

  errors = ['ui.k: bad indent'];
  // Past the queries' stale time, coming back to the tab reads the graph again.
  await page.clock.fastForward(10_000);
  await page.evaluate(() => window.dispatchEvent(new Event('visibilitychange')));
  await expect(listed).toHaveText(errors);
});

test('a handoff check that failed says why', async ({ page }) => {
  await failReport(page, 'check*', 'git is missing');
  await page.goto('/w/self/change');
  const handoff = page.getByRole('region', { name: 'Handoff' });
  await expect(handoff).toContainText('Could not run the check.');
  await expect(handoff).toContainText('git is missing');
});

test('an entity whose history failed says why, and the rest of its page reads', async ({
  page,
}) => {
  await failReport(page, 'history/*', 'git is missing');
  await page.goto('/w/self/e/operation.run_check');
  const why = page.getByRole('region', { name: 'Why' });
  await expect(why).toContainText('Could not read the history.');
  await expect(why).toContainText('git is missing');
  await expect(page.getByRole('heading', { level: 1, name: 'Run check' })).toBeVisible();
});
