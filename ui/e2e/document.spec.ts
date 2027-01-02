import type { Page } from '@playwright/test';
import { expect, test } from '@playwright/test';
import { searchParam, watchErrors } from './page.ts';
import { entityTitle } from './report.ts';

const COMPILE = 'operation.compile_bundle';
const documentAt = (key: string) => `/w/self?view=read&spec=false&at=${key}`;

function partsOf(page: Page) {
  const doc = page.getByRole('main', { name: 'Document' });
  const place = doc.getByRole('navigation', { name: 'Place in the document' });
  return {
    doc,
    place,
    /** The last name of the breadcrumb: where the reader is. */
    here: place.locator('[aria-current="location"]'),
    pane: page.getByRole('complementary', { name: 'Entity', exact: true }),
    /** The entity view, showing `key`. */
    inspected: (key: string) => page.locator(`[data-inspected="${key}"]`),
    entry: (key: string) => doc.locator(`article[data-entity-key="${key}"]`),
  };
}

for (const { device, viewport } of [
  { device: 'desktop', viewport: { width: 1440, height: 900 } },
  { device: 'phone', viewport: { width: 360, height: 740 } },
]) {
  test(`the bar stays as the text scrolls and names the reader's place, on a ${device}`, async ({
    page,
  }) => {
    const errors = watchErrors(page);
    await page.setViewportSize(viewport);
    const title = await entityTitle(page, 'self', COMPILE);
    await page.goto(documentAt(COMPILE));
    const { doc, place, here, entry } = partsOf(page);
    await expect(here).toHaveAttribute('title', title);
    // The controls beside it take another width once their font has loaded.
    await page.evaluate(() => document.fonts.ready.then(() => undefined));
    const bar = await place.boundingBox();
    const landed = await entry(COMPILE).boundingBox();
    expect(landed?.y, 'a landing is clear of the bar').toBeGreaterThan(
      (bar?.y ?? 0) + (bar?.height ?? 0),
    );

    await doc.hover({ position: { x: 150, y: 300 } });
    await page.mouse.wheel(0, 2400);
    await expect(here).not.toHaveAttribute('title', title);
    expect(await place.boundingBox(), 'the bar has not moved').toEqual(bar);

    // The name before the last is the section the entry stands in. At a facet's own heading a phone's
    // bar has one name, so read on to an entry.
    const section = place.getByRole('button').nth(-2);
    await expect(async () => {
      if ((await section.count()) === 0) {
        await page.mouse.wheel(0, 200);
      }
      await expect(section).toBeVisible({ timeout: 500 });
    }).toPass();
    const name = (await section.getAttribute('title')) ?? '';
    await section.click();
    await expect(here).toHaveAttribute('title', name);

    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });
}

test('the inspector follows the reader through the text, and a pin holds it', async ({ page }) => {
  const errors = watchErrors(page);
  await page.goto('/w/self?view=read');
  const { doc, here, pane, entry } = partsOf(page);
  const shown = page.locator('[data-inspected]');
  const key = async () => (await shown.getAttribute('data-inspected')) ?? '';
  const first =
    (await doc.locator('article[data-entity-key]').first().getAttribute('data-entity-key')) ?? '';
  await expect(shown).toHaveAttribute('data-inspected', first);

  // Scrolling on, it shows the entry the bar names, and the text does not move for it.
  await doc.hover({ position: { x: 150, y: 300 } });
  await page.mouse.wheel(0, 700);
  await expect(shown).not.toHaveAttribute('data-inspected', first);
  const read = await key();
  await expect(here).toHaveAttribute('title', await entityTitle(page, 'self', read));
  await expect(entry(read).getByRole('button').first()).toHaveAttribute('aria-current', 'true');
  expect(searchParam(page, 'at')).toBe(read);

  const pin = pane.getByRole('button', { name: 'Pin' });
  await pin.click();
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  const place = await here.getAttribute('title');
  await doc.hover({ position: { x: 150, y: 300 } });
  await page.mouse.wheel(0, 1500);
  await expect(here).not.toHaveAttribute('title', place ?? '');
  // It does not change within four times what a place takes to settle.
  const moved = async () => {
    await expect(shown).not.toHaveAttribute('data-inspected', read, { timeout: 600 });
  };
  await expect(moved()).rejects.toThrow();

  await pin.click();
  await expect(shown).not.toHaveAttribute('data-inspected', read);
  await expect(here).toHaveAttribute('title', await entityTitle(page, 'self', await key()));
  expect(errors).toEqual([]);
});

test('selecting an entry shows it whole beside the text, and a reference there selects in turn', async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.goto('/w/self?view=read');
  const { doc, pane, entry, inspected } = partsOf(page);
  const first = doc.locator('article[data-entity-key]').first();
  const key = (await first.getAttribute('data-entity-key')) ?? '';
  await expect(inspected(key)).toBeVisible();
  const resting = await first.boundingBox();

  await first.getByRole('button').first().click();
  await expect(inspected(key)).toBeVisible();
  expect(await first.boundingBox(), 'the text keeps its place and its width').toEqual(resting);
  const reference = inspected(key).locator('a[data-ref]').first();
  const next = (await reference.getAttribute('data-ref')) ?? '';
  // Everything it says is within the pane, its decisions and history included.
  await expect(reference).toBeVisible();
  const beyond = await pane.evaluate(
    (element) => element.getBoundingClientRect().right - document.documentElement.clientWidth,
  );
  expect(Math.round(beyond)).toBeLessThanOrEqual(0);

  await reference.click();
  await expect(inspected(next)).toBeVisible();
  await expect(entry(next)).toBeInViewport();
  expect(searchParam(page, 'at')).toBe(next);
  await page.goBack();
  await expect(inspected(key)).toBeVisible();
  await expect(entry(key)).toBeInViewport();
  expect(errors).toEqual([]);
});

test('the inspector holds the declaration, whose references select and whose place opens the file', async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.goto(`/w/self?view=read&at=${COMPILE}`);
  const { inspected } = partsOf(page);
  const declaration = (key: string) =>
    inspected(key).getByRole('region', { name: '.ael', exact: true });
  await expect(declaration(COMPILE).locator('code')).toContainText(COMPILE.split('.')[1] ?? '');

  // A reference in the source selects what it names, as one anywhere else in the inspector does.
  await declaration(COMPILE)
    .getByTitle(/^Component /)
    .first()
    .click();
  await expect(inspected(COMPILE)).toHaveCount(0);
  const next = searchParam(page, 'at') ?? '';
  // The link names the declaration's last line once the source has loaded.
  await expect(declaration(next).locator('code')).toBeVisible();

  await declaration(next).getByRole('link').click();
  await expect(page).toHaveURL(/\/file\/\.ael\/.*#L\d+-L\d+$/);
  await expect(page.locator('[data-line][data-selected]').first()).toBeVisible();
  expect(errors).toEqual([]);
});

test("the inspector's links follow its sections, and each brings its own into view", async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.goto(`/w/self?view=read&at=${COMPILE}`);
  const { pane, inspected } = partsOf(page);
  const links = pane.getByRole('navigation', { name: 'Sections' }).getByRole('button');
  const sections = inspected(COMPILE).locator('section[data-section]');
  const names = () => sections.evaluateAll((all) => all.map((one) => one.dataset.section ?? ''));
  // The Git history comes last, and after the rest.
  await expect(inspected(COMPILE).getByRole('region', { name: 'History' })).toBeAttached();
  await expect(links).toHaveText(await names());
  for (const name of await names()) {
    await links.getByText(name, { exact: true }).click();
    await expect(inspected(COMPILE).locator(`section[data-section="${name}"]`)).toBeInViewport();
  }
  await expect(links.first(), 'the links stay as the sections scroll').toBeInViewport();
  expect(errors).toEqual([]);
});

test('a pane dragged wide draws the steps of each flow selected in turn', async ({ page }) => {
  await page.setViewportSize({ width: 2000, height: 900 });
  await page.addInitScript(() => localStorage.setItem('ael.shell.spec.width', '900'));
  const flows = ['flow.before_sleep', 'flow.command_lifecycle'] as const;
  await page.goto(`/w/redis?view=read&at=${flows[0]}`);
  const { entry, inspected } = partsOf(page);
  const drawn = async (key: string) =>
    expect(
      inspected(key).getByRole('figure', { name: await entityTitle(page, 'redis', key) }),
    ).toBeVisible();
  await drawn(flows[0]);
  await entry(flows[1]).getByRole('button').first().click();
  await drawn(flows[1]);
});

test('the Explorer folds and unfolds nothing as the reader scrolls, and a click unfolds the row', async ({
  page,
}) => {
  await page.goto('/w/self?view=read&at=component.ael_ast');
  const { doc, entry } = partsOf(page);
  const explorer = page.getByRole('navigation', { name: 'Entities' });
  const rows = explorer.locator('[data-nav-id]');
  const marked = explorer.locator('[aria-current]');
  await expect(marked).toHaveAttribute('data-nav-key', 'component.ael_ast');
  const shown = () => rows.evaluateAll((all) => all.map((row) => row.getAttribute('data-nav-id')));
  const before = await shown();

  // Through other components, then to the foot of the text, whose facet is folded.
  await doc.hover({ position: { x: 150, y: 300 } });
  await page.mouse.wheel(0, 4000);
  await expect(marked).not.toHaveAttribute('data-nav-key', 'component.ael_ast');
  expect(await shown()).toEqual(before);
  await page.mouse.wheel(0, 100_000);
  await expect(marked).toHaveAttribute('data-nav-id', 'layer.reasoning');
  await expect(marked).toBeInViewport();
  expect(await shown()).toEqual(before);

  // A click on another entry goes to it by name.
  const other = entry(searchParam(page, 'at') ?? '').locator(
    'xpath=preceding::article[@data-entity-key][1]',
  );
  const key = (await other.getAttribute('data-entity-key')) ?? '';
  await other.getByRole('button').first().click();
  await expect(marked).toHaveAttribute('data-nav-key', key);
  expect((await shown()).length).toBeGreaterThan(before.length);
});

test('on a phone the selected entry opens in a sheet over the text, and closes', async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto('/w/self?view=read');
  const { doc, inspected } = partsOf(page);
  const first = doc.locator('article[data-entity-key]').first();
  const key = (await first.getAttribute('data-entity-key')) ?? '';
  await first.getByRole('button').first().click();
  await expect(inspected(key)).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
  await page.keyboard.press('Escape');
  await expect(inspected(key)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('an entry names its kind under the pointer, and a click on its text opens a closed pane', async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.goto(documentAt(COMPILE));
  const { entry, inspected } = partsOf(page);
  const next = entry(COMPILE).locator('xpath=following::article[@data-entity-key][1]');
  const key = (await next.getAttribute('data-entity-key')) ?? '';
  const kind = entry(key).locator('[data-kind-name]').first();
  await expect(kind).toHaveCSS('opacity', '0');
  await entry(key).hover();
  await expect(kind).toHaveCSS('opacity', '1');

  await entry(key).locator('[data-body] p').first().click();
  await expect.poll(() => searchParam(page, 'at')).toBe(key);
  await expect(inspected(key)).toBeVisible();
  expect(errors).toEqual([]);
});

test('the document opens with its pane after the map was left with none', async ({ page }) => {
  await page.goto(`/w/self?view=graph&spec=false&at=${COMPILE}`);
  await page
    .getByRole('navigation', { name: 'Perspectives' })
    .getByRole('link', { name: 'Document' })
    .click();
  await expect(partsOf(page).inspected(COMPILE)).toBeVisible();
});

test('the scope is chosen with the keyboard, holds the document to it, and clears', async ({
  page,
}) => {
  const errors = watchErrors(page);
  await page.goto('/w/self?view=read&spec=false');
  const { doc } = partsOf(page);
  const leads = doc.locator('section[id^="sec-component."]');
  await expect(doc.locator('section[id^="sec-layer."]')).not.toHaveCount(0);
  const scope = doc.getByRole('combobox', { name: 'Scope' });
  await scope.focus();
  await page.keyboard.press('Enter');
  const options = page.getByRole('listbox');
  await expect(options).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(options).toBeHidden();
  await expect.poll(() => searchParam(page, 'scope')).toMatch(/^component\./);
  await expect(leads.first()).toBeVisible();
  await expect(doc.locator('section[id^="sec-layer."]')).toHaveCount(0);

  await doc.getByRole('button', { name: 'Clear scope' }).click();
  await expect.poll(() => searchParam(page, 'scope')).toBeNull();
  await expect(doc.locator('section[id^="sec-layer."]')).not.toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a phone sets the scope from the bar', async ({ page }) => {
  const errors = watchErrors(page);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.goto('/w/self?view=read&scope=component.workbench');
  const { doc } = partsOf(page);
  await expect(doc.getByRole('combobox', { name: 'Scope' })).toBeInViewport({ ratio: 1 });
  await doc.getByRole('button', { name: 'Clear scope' }).click();
  await expect.poll(() => searchParam(page, 'scope')).toBeNull();
  await expect(doc.locator('section[id^="sec-layer."]')).not.toHaveCount(0);
  expect(errors).toEqual([]);
});
