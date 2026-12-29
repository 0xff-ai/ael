import { expect, type Page, test } from '@playwright/test';

function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on('pageerror', (err) => errors.push(`pageerror: ${err.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(`console.error: ${msg.text()}`);
  });
  return errors;
}

function searchParam(page: Page, key: string): string | null {
  return new URL(page.url()).searchParams.get(key);
}

test.describe('Workbench journeys', () => {
  test('Spotlight and agent context switch between essential and full scope', async ({
    page,
  }, testInfo) => {
    const key = 'component.ael_engine';
    await page.goto(`/w/self?view=graph&spot=${key}`);
    const scope = page.getByRole('combobox', { name: 'Context scope' });
    await expect(scope).toHaveValue('essential');
    const nodes = (spot: string) => page.locator(`[data-atlas-node][data-spot="${spot}"]`);
    // What only the full scope reaches is set apart until the scope is full, then joins the rest.
    await expect(nodes('related')).not.toHaveCount(0);
    const [kept, related] = [await nodes('kept').count(), await nodes('related').count()];
    await scope.selectOption('full');
    await expect(page).toHaveURL(/contextScope=full/);
    await expect(nodes('related')).toHaveCount(0);
    await expect(nodes('kept')).toHaveCount(kept + related);
    await testInfo.attach('spotlight', { body: await page.screenshot(), contentType: 'image/png' });
    await page.goto(`/w/self/e/${key}?view=context`);
    const context = page.getByRole('region', { name: 'Agent context' });
    await expect(context).toContainText('operation.run_check');
    await scope.selectOption('essential');
    await expect(context).toContainText(
      'invariant.context_projection_preserves_roots_and_invariants',
    );
    await expect(context).not.toContainText('operation.run_check');
    await testInfo.attach('essential context', {
      body: await page.screenshot(),
      contentType: 'image/png',
    });
  });

  test('every system view (graph, overview, read, spec) is reachable via URL without errors', async ({
    page,
  }) => {
    const errors = watchErrors(page);
    const views: readonly { view: string; mainLabel: string; tabName: string }[] = [
      { view: 'graph', mainLabel: 'System map', tabName: 'System map' },
      { view: 'overview', mainLabel: 'System', tabName: 'Overview' },
      { view: 'read', mainLabel: 'Document', tabName: 'Document' },
      { view: 'spec', mainLabel: '.ael source', tabName: '.ael' },
    ];

    for (const { view, mainLabel, tabName } of views) {
      await page.goto(`/w/self?view=${view}`);
      await expect(page.getByRole('main', { name: mainLabel })).toBeVisible();
      const nav = page.getByRole('navigation', { name: 'Perspectives' });
      await expect(nav.getByRole('link', { name: tabName })).toHaveAttribute(
        'aria-current',
        'page',
      );
      expect(searchParam(page, 'view')).toBe(view);
    }

    expect(errors).toEqual([]);
  });

  test('at= selection survives switching between system views', async ({ page }) => {
    const errors = watchErrors(page);
    const targetKey = 'component.ael_engine';
    await page.goto(`/w/self?view=graph&at=${targetKey}`);
    await expect(page.getByRole('main', { name: 'System map' })).toBeVisible();
    expect(searchParam(page, 'at')).toBe(targetKey);

    const nav = page.getByRole('navigation', { name: 'Perspectives' });

    await nav.getByRole('link', { name: 'Document' }).click();
    await expect(page.getByRole('main', { name: 'Document' })).toBeVisible();
    expect(searchParam(page, 'view')).toBe('read');
    expect(searchParam(page, 'at')).toBe(targetKey);

    await nav.getByRole('link', { name: '.ael' }).click();
    await expect(page.getByRole('main', { name: '.ael source' })).toBeVisible();
    expect(searchParam(page, 'view')).toBe('spec');
    expect(searchParam(page, 'at')).toBe(targetKey);

    await nav.getByRole('link', { name: 'System map' }).click();
    await expect(page.getByRole('main', { name: 'System map' })).toBeVisible();
    expect(searchParam(page, 'view')).toBe('graph');
    expect(searchParam(page, 'at')).toBe(targetKey);

    expect(errors).toEqual([]);
  });

  test('monograph order and density switching updates URL and rendered structure', async ({
    page,
  }) => {
    const errors = watchErrors(page);
    await page.goto('/w/self?view=read');
    const doc = page.getByRole('main', { name: 'Document' });
    await expect(doc).toBeVisible();

    // Order switching via Explorer's Group by controls
    const groupBy = page.getByRole('group', { name: 'Group by' });
    await expect(groupBy.getByRole('button', { name: 'By facet' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(doc.locator('section[id^="sec-layer."]')).not.toHaveCount(0);

    await groupBy.getByRole('button', { name: 'By component' }).click();
    await expect.poll(() => searchParam(page, 'order')).toBe('component');
    await expect(groupBy.getByRole('button', { name: 'By component' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(doc.locator('section[id^="sec-component."]')).not.toHaveCount(0);

    await groupBy.getByRole('button', { name: 'By file' }).click();
    await expect.poll(() => searchParam(page, 'order')).toBe('file');
    await expect(groupBy.getByRole('button', { name: 'By file' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect(doc.locator('section[id^="sec-file."]')).not.toHaveCount(0);

    await groupBy.getByRole('button', { name: 'By facet' }).click();
    await expect.poll(() => searchParam(page, 'order')).toBeNull();
    await expect(doc.locator('section[id^="sec-layer."]')).not.toHaveCount(0);

    // Density switching: full renders inline fields that headline folds away
    const density = doc.getByRole('group', { name: 'Density' });
    await expect(density.getByRole('button', { name: 'Prose' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );

    await density.getByRole('button', { name: 'Headline' }).click();
    await expect.poll(() => searchParam(page, 'density')).toBe('headline');
    await expect(density.getByRole('button', { name: 'Headline' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    const headlineFields = await doc.locator('[data-field]').count();

    await density.getByRole('button', { name: 'Full' }).click();
    await expect.poll(() => searchParam(page, 'density')).toBe('full');
    await expect(density.getByRole('button', { name: 'Full' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await expect.poll(() => doc.locator('[data-field]').count()).toBeGreaterThan(headlineFields);

    await density.getByRole('button', { name: 'Prose' }).click();
    await expect.poll(() => searchParam(page, 'density')).toBeNull();

    expect(errors).toEqual([]);
  });

  test('toggling marks and graph overlays updates URL cleanly', async ({ page }) => {
    const errors = watchErrors(page);
    await page.goto('/w/self?view=graph');
    await expect(page.getByRole('main', { name: 'System map' })).toBeVisible();

    // Marks switch in the top bar
    const marks = page.getByRole('group', { name: 'Marks' });
    await marks.getByRole('button', { name: 'Health' }).click();
    await expect.poll(() => searchParam(page, 'marks')).toBe('health');

    await marks.getByRole('button', { name: 'Pinned' }).click();
    await expect.poll(() => searchParam(page, 'marks')).toBe('health,pinned');

    await marks.getByRole('button', { name: 'Health' }).click();
    await expect.poll(() => searchParam(page, 'marks')).toBe('pinned');

    await marks.getByRole('button', { name: 'Pinned' }).click();
    await expect.poll(() => searchParam(page, 'marks')).toBeNull();

    // Overlays switch in the System map toolbar (default: Flows only -> bare URL)
    const overlays = page.getByRole('group', { name: 'Overlays' });
    await expect(overlays.getByRole('button', { name: 'Flows' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    expect(searchParam(page, 'overlays')).toBeNull();

    await overlays.getByRole('button', { name: 'Boundaries' }).click();
    await expect.poll(() => searchParam(page, 'overlays')).toBe('boundaries,flows');

    await overlays.getByRole('button', { name: 'Flows' }).click();
    await expect.poll(() => searchParam(page, 'overlays')).toBe('boundaries');

    await overlays.getByRole('button', { name: 'Boundaries' }).click();
    await expect.poll(() => searchParam(page, 'overlays')).toBe('none');

    await overlays.getByRole('button', { name: 'Flows' }).click();
    await expect.poll(() => searchParam(page, 'overlays')).toBeNull();

    expect(errors).toEqual([]);
  });

  test('theme choice persists across page.reload()', async ({ page }) => {
    const errors = watchErrors(page);
    await page.goto('/w/self?view=overview&theme=light');
    const html = page.locator('html');
    await expect(html).toHaveAttribute('data-theme', 'light');

    await page.getByRole('button', { name: 'Switch to dark theme' }).click();
    await expect(html).toHaveAttribute('data-theme', 'dark');
    await expect.poll(() => searchParam(page, 'theme')).toBe('dark');

    await page.reload();
    await expect(html).toHaveAttribute('data-theme', 'dark');
    expect(searchParam(page, 'theme')).toBe('dark');

    await page.getByRole('button', { name: 'Switch to light theme' }).click();
    await expect(html).toHaveAttribute('data-theme', 'light');
    await page.reload();
    await expect(html).toHaveAttribute('data-theme', 'light');
    expect(searchParam(page, 'theme')).toBe('light');

    expect(errors).toEqual([]);
  });

  test('mobile 360px viewport has zero horizontal scroll and accessible drawer close control', async ({
    page,
  }) => {
    const errors = watchErrors(page);
    await page.setViewportSize({ width: 360, height: 800 });

    for (const [view, mainLabel] of [
      ['graph', 'System map'],
      ['overview', 'System'],
      ['read', 'Document'],
      ['spec', '.ael source'],
    ] as const) {
      await page.goto(`/w/self?view=${view}`);
      await expect(page.getByRole('main', { name: mainLabel })).toBeVisible();
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow, `horizontal overflow on view=${view}`).toBeLessThanOrEqual(0);
    }

    // Open the Explorer drawer and verify it exposes an accessible close button
    await page.goto('/w/self?view=read');
    await expect(page.getByRole('main', { name: 'Document' })).toBeVisible();
    await page.getByRole('button', { name: 'Open explorer' }).click();
    const drawer = page.getByRole('dialog', { name: 'Explorer' });
    await expect(drawer).toBeVisible();

    const closeBtn = drawer.getByRole('button', { name: 'Close explorer' });
    await expect(closeBtn).toBeVisible();
    await closeBtn.click();
    await expect(drawer).toBeHidden();

    expect(errors).toEqual([]);
  });
});
