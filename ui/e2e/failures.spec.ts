// What the Workbench shows when a report fails or carries errors.
import { expect, test } from '@playwright/test';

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
