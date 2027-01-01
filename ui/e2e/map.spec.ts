import { expect, test } from '@playwright/test';
import { searchParam, watchErrors } from './page.ts';

test('selecting on the map moves no box and leaves a closed pane closed until asked', async ({
  page,
}) => {
  const errors = watchErrors(page);
  const targetKey = 'component.ael_engine';
  await page.goto('/w/self?view=graph&spec=false');
  const map = page.getByRole('region', { name: 'System graph' });
  const target = map.locator(`[data-atlas-key="${targetKey}"]`);
  await expect(target).toBeVisible();
  const boxes = () =>
    map.locator('[data-atlas-node]').evaluateAll((nodes) =>
      nodes.map((node) => {
        const { x, y, width, height } = node.getBoundingClientRect();
        return [x, y, width, height].map(Math.round);
      }),
    );
  const resting = await boxes();
  const explorer = page.getByRole('navigation', { name: 'Explorer' });
  const explorerBox = await explorer.boundingBox();

  await target.click();
  await expect(target).toHaveAttribute('aria-current', /./);
  expect(searchParam(page, 'at')).toBe(targetKey);
  expect(searchParam(page, 'spec')).toBe('false');
  expect(await boxes()).toEqual(resting);

  await page.getByTestId('map-reading').getByRole('button', { name: 'Entity' }).click();
  await expect(page.locator(`[data-inspected="${targetKey}"]`)).toBeVisible();
  expect(searchParam(page, 'spec')).toBeNull();
  expect(await explorer.boundingBox()).toEqual(explorerBox);
  expect(searchParam(page, 'at')).toBe(targetKey);

  expect(errors).toEqual([]);
});

test('a selected box gets a line for each use that a longer path implies', async ({ page }) => {
  const errors = watchErrors(page);
  await page.goto('/w/self?view=graph&spec=false');
  const map = page.getByRole('region', { name: 'System graph' });
  const implied = map.locator('[data-edge="component.ael_engine uses component.ael_model"]');
  const engine = map.locator('[data-atlas-key="component.ael_engine"]');
  await expect(engine).toBeVisible();
  await expect(implied).toHaveCount(0);

  await engine.click();
  await expect(implied).toHaveCount(1);
  expect(errors).toEqual([]);
});

test('arrow keys on the map go to what stands that way, from an interface too', async ({
  page,
}) => {
  await page.goto('/w/self?view=graph&spec=false');
  const map = page.getByRole('region', { name: 'System graph' });
  const node = (key: string) => map.locator(`[data-atlas-key="${key}"]`);
  // The interface stands above the component that implements it, with no box between them.
  await node('interface.command_line').focus();
  await page.keyboard.press('ArrowDown');
  await expect(node('component.cli_and_dist')).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(node('interface.command_line')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect.poll(() => searchParam(page, 'at')).toBe('component.cli_and_dist');
  await page.keyboard.press('Escape');
  await expect.poll(() => searchParam(page, 'at')).toBeNull();
});

for (const { device, viewport } of [
  { device: 'desktop', viewport: { width: 1440, height: 800 } },
  { device: 'phone', viewport: { width: 360, height: 740 } },
]) {
  test(`the key names a box's parts and every facet, on a ${device}`, async ({ page }) => {
    const errors = watchErrors(page);
    await page.setViewportSize(viewport);
    await page.goto('/w/self?view=graph&spec=false');
    const open = page.getByRole('button', { name: 'Key', exact: true });
    await open.click();
    const key = page.getByRole('dialog', { name: 'Key' });
    for (const part of ['Kind', 'Name', 'Inside', 'Statement', 'Open']) {
      await expect(key.getByText(part, { exact: true })).toBeVisible();
    }
    for (const facet of ['Intent', 'Architecture', 'Behavior', 'Reasoning']) {
      await expect(key.getByRole('term').filter({ hasText: facet })).toBeVisible();
    }
    const box = await key.boundingBox();
    expect(box?.x).toBeGreaterThanOrEqual(0);
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(viewport.width);

    await page.keyboard.press('Escape');
    await expect(key).toBeHidden();
    await open.click();
    await key.getByRole('button', { name: 'Close key' }).click();
    await expect(key).toBeHidden();
    expect(errors).toEqual([]);
  });
}
