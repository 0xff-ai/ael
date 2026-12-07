import { expect, type Locator, type Page, test } from '@playwright/test';

// Reads the page through roles and the document column's test id, and takes expected numbers
// and words from the API. The viewport is 1440: the Explorer always docked beside the page (its
// sash is allotment's `.sash`), the page one column that scrolls on its own, never the window.
// Two primary modes share it: the System Map, a full-bleed canvas whose selection is `at`, and
// the Document, one continuous text whose margin shows the grounding of what the reader points
// at. `fits` checks nothing spills sideways.

const RUN_CHECK = /\/w\/self\/e\/operation\.ael_engine%3A%3Arun_check(\?|$)/;
/** A middle dot, which no chrome or copy uses. */
const DOT = '\u00b7';

/** `[?&]name=value` in the URL, the value as the router encodes it. */
const param = (name: string, value: string) =>
  new RegExp(`[?&]${name}=${encodeURIComponent(value).replaceAll('.', '\\.')}(&|$)`);

test('the mobile shell opens live architecture, scan and file contracts', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  const doc = page.getByTestId('document');
  const rules = doc.getByTestId('system-map');
  const contract = doc.getByTestId('edit-contract');
  const fits = async () => {
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
    await expect(doc).not.toContainText(DOT);
  };

  const mapResponse = page.waitForResponse('**/api/w/self/map');
  await page.goto('/w/self');
  expect((await mapResponse).ok()).toBe(true);
  await expect(
    rules.locator('dl').getByText('present (unverified)', { exact: true }),
  ).toBeVisible();
  await fits();
  await doc.getByRole('link', { name: 'AEL Model', exact: true }).first().click();
  await expect(page).toHaveURL(/\/w\/self\/e\/component\.ael_model(\?|$)/);
  await page.goBack();
  await expect(rules).toBeVisible();

  const scanResponse = page.waitForResponse('**/api/w/self/scan');
  await doc.getByText('Repository scan', { exact: true }).click();
  expect((await scanResponse).ok()).toBe(true);
  await expect(doc.getByRole('heading', { name: 'Directory boundaries' })).toBeVisible();
  await fits();

  const openJump = page.getByRole('button', { name: 'Jump', exact: true });
  await openJump.click();
  const jump = page.getByRole('combobox', { name: 'Jump' });
  await jump.fill('/crates/ael-model/src/lib.rs');
  const existing = page.waitForResponse('**/api/w/self/contract?file=*');
  await jump.press('Enter');
  expect((await existing).ok()).toBe(true);
  await expect(
    contract.getByRole('link', { name: 'AEL Model', exact: true }).first(),
  ).toBeVisible();
  await fits();

  const prospective = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-model/src/new_prospective.rs');
  expect((await prospective).ok()).toBe(true);
  await expect(contract.getByText('Prospective', { exact: true })).toBeVisible();
  await expect(
    contract.getByRole('link', { name: 'AEL Model', exact: true }).first(),
  ).toBeVisible();
  await fits();

  await openJump.click();
  await jump.fill('/crates/ael-model/src/another_prospective.rs');
  const another = page.waitForResponse('**/api/w/self/contract?file=*');
  await jump.press('Enter');
  await expect(page).toHaveURL(/\/w\/self\/file\/crates\/ael-model\/src\/another_prospective\.rs$/);
  expect((await another).ok()).toBe(true);
  await expect(contract.getByText('Prospective', { exact: true })).toBeVisible();
});

test('jump: Enter places the reader in the document, cmd-Enter opens the page; theme, a mark, the check', async ({
  page,
  request,
}) => {
  const check = await (await request.get('/api/w/self/check')).json();
  await page.goto('/w/self?theme=light');
  const doc = page.getByTestId('document');

  await page.getByRole('button', { name: 'Jump', exact: true }).click();
  const field = page.getByRole('combobox', { name: 'Jump' });
  await expect(field).toBeFocused();
  await field.pressSequentially('run check');
  await field.press('Enter');
  await expect(page).toHaveURL(/[?&]view=read/);
  await expect(page).toHaveURL(param('at', 'operation.ael_engine::run_check'));
  const passage = page.locator('[id="item-operation.ael_engine::run_check"]');
  await expect(passage).toBeInViewport();
  await page.screenshot({ path: 'e2e/artifacts/app-document-at.png' });

  await page.keyboard.press('ControlOrMeta+k');
  await field.pressSequentially('run check');
  await field.press('ControlOrMeta+Enter');
  await expect(page).toHaveURL(RUN_CHECK);
  const entity = doc.locator('[data-entity-key="operation.ael_engine::run_check"]');
  await expect(entity.getByRole('heading', { level: 1, name: 'Run check' })).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/app-entity.png' });

  // On a page a reference is a way to its own page.
  const ref = entity.locator('article').getByRole('link').first();
  const key = (await ref.getAttribute('data-ref')) ?? '';
  await ref.click();
  await expect(page).toHaveURL(
    new RegExp(`/e/${encodeURIComponent(key).replaceAll('.', '\\.')}(\\?|$)`),
  );
  await page.goBack();
  await expect(page).toHaveURL(RUN_CHECK);

  await page.getByRole('button', { name: 'Switch to dark theme' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');

  // Marks annotate and travel with the reader.
  await page.getByRole('button', { name: 'Health', exact: true }).click();
  await expect(page).toHaveURL(/marks=health/);
  await expect(entity.getByRole('heading', { level: 1, name: 'Run check' })).toBeVisible();

  // A clean check keeps the top bar quiet: the check is a perspective.
  await page
    .getByRole('navigation', { name: 'Perspectives' })
    .getByRole('link', { name: 'Health check', exact: true })
    .click();
  await expect(page).toHaveURL(/\/w\/self\/check\?.*marks=health/);
  const { modeled_public_symbols: modeled, total_public_symbols: total } = check.coverage;
  await expect(doc.getByText(`${modeled} / ${total}`, { exact: true })).toBeVisible();
  await expect(doc.getByText(check.coverage_label, { exact: true })).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/app-check-dark.png' });
});

/** Drags the sash at `sash` by `dx` across (or `dy` down) with the mouse. */
async function drag(page: Page, sash: Locator, dx: number, dy = 0) {
  const box = await sash.boundingBox();
  if (box === null) throw new Error('no sash');
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 8 });
  await page.mouse.up();
}

/**
 * Nothing spills: the window never scrolls, and nothing overflows sideways, in it, in the page
 * that scrolls on its own, or in the Explorer.
 */
async function fits(page: Page, what?: string) {
  const laid = await page.evaluate(() => {
    const columns = document.querySelectorAll('#page, nav[aria-label="Explorer"]');
    let sideways = 0;
    for (const c of columns) sideways += c.scrollWidth - c.clientWidth;
    const root = document.documentElement;
    return { width: root.scrollWidth + sideways, height: root.scrollHeight };
  });
  expect(laid, what).toEqual(page.viewportSize());
}

test('the Explorer is always there, its edge dragging between 220 and 420, kept across a reload', async ({
  page,
}) => {
  await page.goto('/w/self/e/component.ael_ast?theme=light');
  const tree = page.getByRole('navigation', { name: 'Entities' });
  await expect(tree).toBeVisible();

  // In component order the component row is the component: once, its hosted entries under it.
  await page.getByRole('button', { name: 'By component' }).click();
  await expect(tree.getByRole('link', { name: 'AEL AST', exact: true })).toHaveCount(1);
  await expect(tree.getByRole('button', { name: 'Collapse AEL AST' })).toBeVisible();
  await expect(tree.getByRole('link', { name: 'Symbol index', exact: true })).toBeVisible();

  // Nothing folds it: no toggle, and the shortcut leaves it where it is.
  await expect(page.getByRole('button', { name: /(Open|Close) explorer/i })).toHaveCount(0);
  await page.keyboard.press('ControlOrMeta+b');
  await expect(tree).toBeVisible();

  // Its edge drags, between its floor and its ceiling; the width survives a reload.
  const explorer = page.getByRole('navigation', { name: 'Explorer' });
  const width = async () => Math.round((await explorer.boundingBox())?.width ?? Number.NaN);
  expect(await width()).toBe(280);
  const edge = page.locator('.sash.sash-vertical').first();
  await drag(page, edge, 400);
  await expect.poll(width).toBe(420);
  await page.reload();
  await expect(tree).toBeVisible();
  await expect.poll(width).toBe(420);
  await drag(page, edge, -600);
  await expect.poll(width).toBe(220);

  // At 1280 and at 1024 it is still there.
  for (const w of [1280, 1024]) {
    await page.setViewportSize({ width: w, height: 800 });
    await expect(tree).toBeVisible();
    await fits(page, `at ${w}`);
  }
});

test('an Explorer row takes the reader there: in the document it scrolls to it, on the map it selects it', async ({
  page,
}) => {
  await page.goto('/w/self?view=read&order=component&theme=light');
  const tree = page.getByRole('navigation', { name: 'Entities' });
  await tree.getByRole('link', { name: 'AEL Engine', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=read/);
  await expect(page).toHaveURL(param('at', 'component.ael_engine'));
  await expect(page.locator('[id="item-component.ael_engine"]')).toBeInViewport();

  await page.goto('/w/self?view=graph&order=component&theme=light');
  await tree.getByRole('link', { name: 'AEL Engine', exact: true }).click();
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page).toHaveURL(param('at', 'component.ael_engine'));
  await expect(page.locator('[data-map-card="component.ael_engine"]')).toBeVisible();
});

test('the perspectives lead the page by name; the sidemap and the Explorer sit level with it', async ({
  page,
}) => {
  await page.goto('/w/self/e/component.ael_ast?theme=light');
  const perspectives = page.getByRole('navigation', { name: 'Perspectives' });
  const tab = (name: string) => perspectives.getByRole('link', { name, exact: true });
  await expect(tab('Document')).toHaveAttribute('aria-current', 'true');
  const top = async (selector: string) => (await page.locator(selector).boundingBox())?.y;
  const level = await top('#page');
  expect(await top('nav[aria-label="Explorer"]')).toBe(level);
  expect(await top('canvas')).toBe(level);

  await tab('Agent context').click();
  await expect(page).toHaveURL(/\/e\/component\.ael_ast\?.*view=context/);
  await expect(tab('Agent context')).toHaveAttribute('aria-current', 'page');
  await tab('Document').click();
  await expect(page).not.toHaveURL(/[?&]view=/);
  await expect(page.getByTestId('document').getByRole('heading', { level: 1 })).toHaveText(
    'AEL AST',
  );
  // The Document and the System Map open at the page's entity.
  await tab('Document').click();
  await expect(page).toHaveURL(/\/w\/self\?.*view=read/);
  await expect(page).toHaveURL(param('at', 'component.ael_ast'));
  await expect(tab('Document')).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('[id="item-component.ael_ast"]')).toBeInViewport();
  await tab('System map').click();
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page).toHaveURL(param('at', 'component.ael_ast'));
  await expect(page.locator('[data-map-card="component.ael_ast"]')).toBeVisible();
  for (const [name, url] of [
    ['Health check', /\/w\/self\/check/],
    ['Revision diff', /\/w\/self\/change/],
    ['Overview', /\/w\/self\?theme=light$/],
  ] as const) {
    await tab(name).click();
    await expect(page).toHaveURL(url);
    await expect(tab(name)).toHaveAttribute('aria-current', 'page');
  }
});

test('the boundary chart: the map link, +N more, a row lights, a click its page', async ({
  page,
}) => {
  await page.goto('/w/self/e/component.ael_model?theme=light');
  const chart = page.getByRole('region', { name: 'Boundaries of AEL Model' });
  await expect(chart.getByText('public', { exact: true })).toBeVisible();
  await expect(chart.getByText('external', { exact: true })).toHaveCount(0);

  // Seven bans: five drawn, the rest folded until asked for.
  await expect(chart.getByRole('link', { name: 'Tree-sitter', exact: true })).toHaveCount(0);
  await chart.getByRole('button', { name: '2 more: forbids' }).click();
  await expect(chart.getByRole('link', { name: 'Tree-sitter', exact: true })).toBeVisible();

  // Bans sit under Components, named on their branch; hovering a row lights its branch alone.
  await expect(chart.getByRole('heading', { name: 'Components' })).toBeVisible();
  const kcl = chart.getByRole('link', { name: 'AEL KCL', exact: true });
  await kcl.hover();
  // The forbids trunk and the row's own tick.
  await expect(chart.locator('path[data-lit="lit"]')).toHaveCount(2);
  await expect(chart.locator('path[data-lit="rest"]')).toHaveCount(0);

  await kcl.click();
  await expect(page).toHaveURL(/\/w\/self\/e\/component\.ael_kcl(\?|$)/);

  // The way into the map lands on the component, selected.
  await page
    .getByRole('region', { name: 'Boundaries of AEL KCL' })
    .getByRole('link', { name: 'AEL KCL on the system map' })
    .click();
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(page).toHaveURL(param('at', 'component.ael_kcl'));
  await expect(page.locator('[data-atlas-key="component.ael_kcl"]')).toHaveAttribute(
    'aria-current',
    /^(true|page)$/,
  );
});

test('history folds to one row, and opens into its timeline', async ({ page }) => {
  // The history is a git walk: on a cold server it lands after the page.
  const response = page.waitForResponse((r) => r.url().endsWith('/history/component.ael_model'));
  await page.goto('/w/self/e/component.ael_model?theme=light');
  expect((await response).ok()).toBe(true);
  const history = page.getByTestId('document').getByRole('region', { name: 'History' });
  const row = history.getByRole('button').first();
  await expect(row).toHaveAttribute('aria-expanded', 'false');
  await expect(row).toHaveAccessibleName(/^History \d+ changes? latest /);
  await row.click();
  await expect(row).toHaveAttribute('aria-expanded', 'true');
  const commit = history.getByRole('listitem').first().getByRole('button').first();
  await commit.click();
  await expect(commit).toHaveAttribute('aria-expanded', 'true');
});

test('the page is one column at 1704: grounding under the heading, decisions nested in the Why', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1704, height: 960 });
  await page.goto('/w/redis/e/component.rdb?theme=light');
  const doc = page.getByTestId('document');
  await expect(doc.getByRole('heading', { level: 1, name: 'RDB' })).toBeVisible();
  await expect(page.getByRole('complementary', { name: 'Margin' })).toHaveCount(0);
  const strip = doc.getByRole('region', { name: 'Grounding' });
  await strip.getByRole('button', { name: /referenced by/i }).click();
  await expect(strip.getByRole('link').first()).toBeVisible();

  const why = doc.getByRole('region', { name: 'Why' });
  await expect(why.getByRole('heading', { name: 'Decisions' })).toBeVisible();
  await expect(why.getByText(/governed by/i)).toHaveCount(0);
  const decision = why.getByRole('article').filter({ hasText: 'Fork COW snapshots' });
  const rejected = decision.getByRole('button', { name: '2 rejected alternatives' });
  await expect(rejected).toHaveAttribute('aria-expanded', 'false');
  await expect(decision.getByText('mvcc_keyspace')).toHaveCount(0);
  await rejected.click();
  await expect(decision.getByText('mvcc_keyspace')).toBeVisible();
  const assumption = why.getByRole('article').filter({ hasText: 'COW memory headroom' });
  await expect(assumption.getByText('If broken')).toBeVisible();
  await fits(page);
});

test('the document: a reading measure, a quiet margin that follows the pointer, a pin that holds', async ({
  page,
}) => {
  await page.goto('/w/self?view=read&theme=light');
  const margin = page.getByRole('complementary', { name: 'Margin' });
  const grounding = margin.locator('[data-grounding]');
  const passages = page.locator('article[data-glide-item]');
  await expect(passages.first()).toBeVisible();
  // Quiet at rest.
  await expect(margin).toBeVisible();
  await expect(grounding).toHaveCount(0);
  // The text holds a generous reading measure, and the spread (text, gutter, margin) sits
  // centred in the page: as much air left of the text as right of the margin.
  const spread = await page
    .locator('.reading')
    .first()
    .evaluate((el) => {
      const text = el.getBoundingClientRect();
      const aside = document.querySelector('aside[data-margin]')?.getBoundingClientRect();
      const page = document.getElementById('page')?.getBoundingClientRect();
      return {
        measure: text.width,
        left: text.left - (page?.left ?? 0),
        right: (page?.right ?? 0) - (aside?.right ?? 0),
      };
    });
  expect(spread.measure).toBeLessThanOrEqual(640);
  expect(spread.measure).toBeGreaterThan(580);
  expect(Math.abs(spread.left - spread.right)).toBeLessThanOrEqual(24);
  await fits(page);

  // The pointer over a passage: its grounding in the margin, level with it.
  const column = page.locator('#page');
  await column.evaluate((el) => {
    el.scrollTop = 2400;
  });
  // Only passages near the view mount, as the column reaches them: wait for the one in the band
  // and the one after it, then hold them by key (a position among mounted ones shifts).
  let keys: string[] = [];
  await expect
    .poll(async () => {
      keys = await passages.evaluateAll((all) => {
        const i = all.findIndex((a) => {
          const top = a.getBoundingClientRect().top;
          return top > 300 && top < 600;
        });
        return i < 0 || i + 1 >= all.length
          ? []
          : [all[i], all[i + 1]].map((a) => a?.getAttribute('data-entity-key') ?? '');
      });
      return keys.length;
    })
    .toBe(2);
  const [key = '', otherKey = ''] = keys;
  const passage = page.locator(`article[data-entity-key="${key}"]`);
  const title = passage.getByRole('button').first();
  await title.hover();
  await expect(grounding).toHaveAttribute('data-grounding', key);
  await expect(margin.getByRole('button', { name: 'Pin' })).toBeVisible();
  // Top-anchored: the card reads from the top of the view, whatever the passage's height, and a
  // hairline in the gutter joins the passage's title to it.
  const cardTop = await grounding.evaluate(
    (el) =>
      el.getBoundingClientRect().top -
      (document.getElementById('page')?.getBoundingClientRect().top ?? 0),
  );
  expect(cardTop).toBeGreaterThanOrEqual(0);
  expect(cardTop).toBeLessThanOrEqual(80);
  await expect(page.locator('[data-connector]')).toHaveAttribute(
    'd',
    /^M[\d.]+ [\d.]+H[\d.]+V[\d.]+H[\d.]+$/,
  );

  // Its title pins it, and places the reader there; the passage does not move.
  const before = (await passage.boundingBox())?.y ?? 0;
  await title.click();
  await expect(page).toHaveURL(param('at', key));
  await expect(margin.getByRole('button', { name: 'Unpin' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  expect(Math.abs(((await passage.boundingBox())?.y ?? 0) - before)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: 'e2e/artifacts/document-pinned.png' });
  // Pinned, the margin holds while the pointer moves on.
  const other = page.locator(`article[data-entity-key="${otherKey}"]`);
  await other.getByRole('button').first().hover();
  await page.waitForTimeout(400);
  await expect(grounding).toHaveAttribute('data-grounding', key);
  // Esc lets it go: the margin follows the pointer again.
  await page.keyboard.press('Escape');
  await other
    .getByRole('button')
    .first()
    .hover({ position: { x: 8, y: 4 } });
  await expect(grounding).toHaveAttribute('data-grounding', otherKey);
  // The pin button keeps it; the same title clicked again lets it go.
  await margin.getByRole('button', { name: 'Pin' }).click();
  await expect(margin.getByRole('button', { name: 'Unpin' })).toBeVisible();
  await margin.getByRole('button', { name: 'Unpin' }).click();
  await expect(margin.getByRole('button', { name: 'Pin' })).toBeVisible();
  await other.getByRole('button').first().click();
  await expect(margin.getByRole('button', { name: 'Unpin' })).toBeVisible();
  await other.getByRole('button').first().click();
  await expect(margin.getByRole('button', { name: 'Pin' })).toBeVisible();
});

test('the document: a relation opens its entity in place, recursively, and folds again', async ({
  page,
}) => {
  await page.goto(`/w/self?view=read&theme=light&at=${encodeURIComponent('component.ael_engine')}`);
  const passage = page.locator('[id="item-component.ael_engine"]');
  await expect(passage).toBeInViewport();
  const url = page.url();
  const line = passage.locator('[data-relation]').first();
  const ref = line.locator('[data-ref]').first();
  const key = (await ref.getAttribute('data-ref')) ?? '';
  await ref.click();
  const opened = passage.locator(`[data-inline-entity="${key}"]`);
  await expect(opened).toBeVisible();
  await expect(ref).toHaveAttribute('aria-expanded', 'true');
  // In place: the reader stays where they are.
  expect(page.url()).toBe(url);
  // A relation of what opened opens under it, indented again.
  const inner = opened.locator('[data-relation] [data-ref]').first();
  const innerKey = (await inner.getAttribute('data-ref')) ?? '';
  await inner.click();
  await expect(opened.locator(`[data-inline-entity="${innerKey}"]`)).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/document-inline.png' });
  // The reference folds it again, and its fold button too.
  await ref.click();
  await expect(opened).toHaveCount(0);
  await ref.click();
  await expect(opened).toBeVisible();
  const name = (await opened.getAttribute('aria-label')) ?? '';
  await opened.getByRole('button', { name: `Fold ${name}`, exact: true }).click();
  await expect(opened).toHaveCount(0);
  // Cmd-click pins its grounding in the margin instead.
  await ref.click({ modifiers: ['ControlOrMeta'] });
  const margin = page.getByRole('complementary', { name: 'Margin' });
  await expect(margin.locator('[data-grounding]')).toHaveAttribute('data-grounding', key);
  await expect(margin.getByRole('button', { name: 'Unpin' })).toBeVisible();
  expect(page.url()).toBe(url);
});

test('the margin grounds an entity in its code: its anchors, then their source', async ({
  page,
}) => {
  const key = 'state.ael_ast::symbol_index';
  // The anchors arrive with the entity's context, after the card opens.
  const context = page.waitForResponse(`**/api/w/self/context/${encodeURIComponent(key)}`);
  await page.goto(`/w/self?view=read&theme=light&at=${encodeURIComponent(key)}`);
  const passage = page.locator(`[id="item-${key}"]`);
  await expect(passage).toBeInViewport();
  await passage.getByRole('button').first().click();
  const card = page
    .getByRole('complementary', { name: 'Margin' })
    .locator(`[data-grounding="${key}"]`);
  await expect(card).toBeVisible();
  await expect(card.getByRole('heading', { name: 'Code', exact: true })).toBeVisible();
  await expect(card.getByText('index::SymbolIndex').first()).toBeVisible();
  expect((await context).ok()).toBe(true);
  await expect(card.locator('[data-anchor]').first()).toBeVisible();
  await expect(card.locator('[data-anchor]').first()).toContainText('crates/ael-ast/');
  await expect(card).not.toContainText(DOT);
  await page.screenshot({ path: 'e2e/artifacts/document-margin-code.png' });
});

test('the whole spec by component: each component leads its entries, and its relations read as lines', async ({
  page,
}) => {
  await page.goto('/w/self?view=read&order=component&theme=light');
  const doc = page.getByTestId('document');
  await expect(doc.getByRole('heading', { level: 2, name: 'AEL AST' })).toBeVisible();
  const lead = page.locator('[id="item-component.ael_ast"]');
  const forbids = lead.locator('[data-relation]').filter({ hasText: 'forbids' }).first();
  await expect(forbids).toBeVisible();
  const ref = forbids.locator('[data-ref]').first();
  await ref.click();
  await expect(
    lead.locator(`[data-inline-entity="${await ref.getAttribute('data-ref')}"]`),
  ).toBeVisible();
});

test('the keyboard: cmd-K, brackets walk the reader, g o', async ({ page }) => {
  await page.goto('/w/self/e/operation.ael_engine::run_check?theme=light');
  await expect(
    page.getByTestId('document').getByRole('heading', { level: 1, name: 'Run check' }),
  ).toBeVisible();

  await page.keyboard.press(']');
  await expect(page).not.toHaveURL(/operation\.ael_engine(::|%3A%3A)run_check/);
  await page.keyboard.press('[');
  await expect(page).toHaveURL(RUN_CHECK);

  await page.keyboard.press('ControlOrMeta+k');
  const field = page.getByRole('combobox', { name: 'Jump' });
  await expect(field).toBeFocused();
  await field.pressSequentially('build context');
  await field.press('Enter');
  await expect(page).toHaveURL(param('at', 'operation.ael_engine::build_context'));
  // Until its exit transition ends, the closing dialog still owns the keys.
  await expect(page.getByRole('dialog')).toHaveCount(0);
  // In the document the brackets move the reader's place.
  await page.keyboard.press(']');
  await expect(page).not.toHaveURL(param('at', 'operation.ael_engine::build_context'));
  await expect(page).toHaveURL(/[?&]view=read/);
  await page.keyboard.press('[');
  await expect(page).toHaveURL(param('at', 'operation.ael_engine::build_context'));

  await page.keyboard.press('g');
  await page.keyboard.press('o');
  await expect(page).toHaveURL(/\/w\/self(\?|$)/);
  await expect(page).not.toHaveURL(/[?&]view=/);
  await page.screenshot({ path: 'e2e/artifacts/app-system.png' });
});

test('jump: Escape hands focus back to the bar, never to the body', async ({ page }) => {
  await page.goto('/w/self?theme=light');
  const trigger = page.getByRole('button', { name: 'Jump', exact: true });
  await trigger.click();
  await expect(page.getByRole('combobox', { name: 'Jump' })).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(trigger).toBeFocused();
  expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);
});

test('the agent context is what `ael inspect` prints, in its order', async ({ page, request }) => {
  const key = 'operation.ael_engine::run_check';
  const context = await (
    await request.get(
      `/api/w/self/context/${encodeURIComponent(key)}?max_tokens=2500&format=markdown`,
    )
  ).json();
  const rendered = page.waitForResponse(`**/api/w/self/context/${encodeURIComponent(key)}?*`);
  await page.goto(`/w/self/e/${key}?view=context&theme=light`);
  expect((await rendered).ok()).toBe(true);
  const payload = page.getByRole('region', { name: 'Agent context' });
  await expect(payload.getByRole('heading', { name: `Context: ${key}` })).toBeVisible();
  const sections = ['Must not violate', 'Verify after editing', 'Anchors & behavior'].filter((s) =>
    context.markdown.includes(`## ${s}`),
  );
  const tops: number[] = [];
  for (const s of sections) {
    const box = await payload.getByRole('heading', { name: s, exact: true }).boundingBox();
    tops.push(box?.y ?? Number.NaN);
  }
  expect(tops).toEqual([...tops].sort((a, b) => a - b));
  await page.screenshot({ path: 'e2e/artifacts/app-entity-context.png', fullPage: true });

  await page.getByRole('button', { name: 'Raw Markdown' }).click();
  await expect(page).toHaveURL(/raw=true/);
  await expect(payload.locator('pre')).toHaveText(context.markdown, { useInnerText: false });
});

test('a file opens on its edit contract alone', async ({ page }) => {
  const contract = page.waitForResponse('**/api/w/self/contract?file=*');
  await page.goto('/w/self/file/crates/ael-engine/src/session/mod.rs?theme=light');
  expect((await contract).ok()).toBe(true);
  const doc = page.getByTestId('document');
  await expect(doc.getByTestId('edit-contract')).toBeVisible();
  await expect(doc.getByRole('button', { name: 'Edit contract', exact: true })).toBeVisible();
  await expect(doc.getByRole('region', { name: 'Agent context' })).toHaveCount(0);
});

test('the change dossier opens HEAD → worktree with the handoff beside it', async ({ page }) => {
  await page.goto('/w/self/change?theme=light');
  const doc = page.getByTestId('document');
  await expect(doc.getByRole('heading', { level: 1, name: 'HEAD → worktree' })).toBeVisible();
  await expect(doc.getByRole('region', { name: 'Handoff', exact: true })).toBeVisible();
  await expect(
    doc
      .getByRole('region', { name: 'Review', exact: true })
      .getByRole('heading', { name: /AEL change review/ }),
  ).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/app-change.png', fullPage: true });
});

test('the whole spec: the hover glides to the nearest passage, and a click places the reader there', async ({
  page,
}) => {
  await page.goto('/w/self?view=read&theme=light');
  const list = page.locator('article[data-glide-item]').first().locator('xpath=../..');
  const passage = async (i: number) => {
    const item = list.locator(':scope > div > article').nth(i);
    const box = await item.boundingBox();
    if (box === null) throw new Error(`passage ${i} has no box`);
    return { key: await item.getAttribute('data-entity-key'), box };
  };
  const a = await passage(0);
  const b = await passage(1);
  // A point in the gap between the two passages, and the passage whose centre is nearer.
  const x = a.box.x + 40;
  const y = (a.box.y + a.box.height + b.box.y) / 2;
  const centre = (r: typeof a) => Math.abs(y - (r.box.y + r.box.height / 2));
  const lit = centre(b) < centre(a) ? b : a;

  await page.mouse.move(x, a.box.y + 4);
  await page.mouse.move(x, y, { steps: 4 });
  const fill = list.locator(':scope > [data-glide]');
  await expect.poll(async () => (await fill.boundingBox())?.y).toBeCloseTo(lit.box.y, 0);
  await expect.poll(async () => (await fill.boundingBox())?.height).toBeCloseTo(lit.box.height, 0);
  await page.screenshot({ path: 'e2e/artifacts/reading-glide.png' });

  await page.mouse.click(x, y);
  await expect(page).toHaveURL(param('at', lit.key ?? ''));
});

test('the map: a hover lights a node’s ties, a click selects it, its card reads on, a drill its interior', async ({
  page,
  request,
}) => {
  await page.goto('/w/self?theme=light');
  const perspectives = page.getByRole('navigation', { name: 'Perspectives' });
  await expect(perspectives.getByRole('link', { name: 'Overview' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await perspectives.getByRole('link', { name: 'System map' }).click();
  await expect(page).toHaveURL(/[?&]view=graph/);
  await expect(perspectives.getByRole('link', { name: 'System map' })).toHaveAttribute(
    'aria-current',
    'page',
  );
  await expect(perspectives.getByRole('link', { name: 'Overview' })).not.toHaveAttribute(
    'aria-current',
  );
  const graph = page.getByTestId('graph');
  const canvas = graph.getByRole('region', { name: 'System graph' });
  const node = (key: string) => canvas.locator(`[data-atlas-key="${key}"]`);
  const box = (key: string) => canvas.locator(`[data-atlas-node]:has([data-atlas-key="${key}"])`);
  const engine = node('component.ael_engine');
  await expect(engine).toBeVisible();
  // Legible from the start: never fitted below 12px type.
  const scale = Number(await canvas.locator('[data-atlas-view]').getAttribute('data-scale'));
  expect(scale).toBeGreaterThanOrEqual(12 / 13 - 0.001);
  await fits(page);
  await page.screenshot({ path: 'e2e/artifacts/graph-system.png' });

  // Arrow keys walk the nodes by position.
  await engine.focus();
  await page.keyboard.press('ArrowDown');
  await expect(canvas.locator('[data-atlas-key]:focus')).not.toHaveAttribute(
    'data-atlas-key',
    'component.ael_engine',
  );
  await engine.blur();

  // A hover lights what it uses and forbids, the rest dimmed; its card previews it.
  await engine.hover();
  await expect(box('component.ael_engine')).toHaveAttribute('data-lit', 'lit');
  await expect(box('component.ael_ast')).toHaveAttribute('data-lit', 'lit');
  await expect(box('component.ontology')).toHaveAttribute('data-lit', 'faded');
  await expect(canvas.locator('[data-forbid]').first()).toBeAttached();
  const card = graph.locator('[data-map-card="component.ael_engine"]');
  await expect(card).toBeVisible();
  await expect(card.getByRole('button', { name: 'Clear selection' })).toHaveCount(0);
  await page.screenshot({ path: 'e2e/artifacts/graph-hover.png' });

  // A click selects it: the card stays, and reads on into the document.
  await engine.click();
  await expect(page).toHaveURL(param('at', 'component.ael_engine'));
  await expect(engine).toHaveAttribute('aria-current', /^(true|page)$/);
  await expect(card.getByRole('button', { name: 'Clear selection' })).toBeVisible();
  await card.getByRole('link', { name: 'Read in document' }).click();
  await expect(page).toHaveURL(/[?&]view=read/);
  await expect(page).toHaveURL(param('at', 'component.ael_engine'));
  await expect(page.locator('[id="item-component.ael_engine"]')).toBeInViewport();
  await page.goBack();
  await expect(card).toBeVisible();

  // The spotlight on the selection: what its context at the budget keeps, from the API.
  await graph.getByRole('button', { name: 'Spotlight', exact: true }).click();
  await expect(page).toHaveURL(param('spot', 'component.ael_engine'));
  const context = await (
    await request.get('/api/w/self/context/component.ael_engine?max_tokens=2500&snippets=true')
  ).json();
  const spotlight = graph.getByRole('region', { name: 'Agent spotlight' });
  await expect(spotlight).toContainText(
    `${context.estimated_tokens.toLocaleString('en-US')} / 2,500 tok`,
  );
  await expect(engine).toHaveAttribute('aria-label', /spotlight root/);
  await page.screenshot({ path: 'e2e/artifacts/graph-spotlight.png' });
  await spotlight.getByRole('button', { name: 'Close spotlight' }).click();
  await expect(page).not.toHaveURL(/[?&]spot=/);

  // Its card drills in: the graph scoped to the component's interior, a level up to go back.
  await card.getByRole('button', { name: 'Inside', exact: true }).click();
  await expect(page).toHaveURL(param('scope', 'component.ael_engine'));
  const interior = graph.getByRole('region', { name: /interior$/ });
  const runCheck = interior.locator('[data-atlas-key="operation.ael_engine::run_check"]');
  await expect(runCheck).toBeVisible();
  await page.screenshot({ path: 'e2e/artifacts/graph-scope.png' });
  await graph.getByRole('navigation', { name: 'Level' }).getByRole('link').first().click();
  await expect(page).not.toHaveURL(/[?&]scope=/);
  await expect(engine).toBeVisible();
  // A double click drills too; cmd-click goes to the page.
  await engine.dblclick();
  await expect(page).toHaveURL(param('scope', 'component.ael_engine'));
  await runCheck.click({ modifiers: ['ControlOrMeta'] });
  await expect(page).toHaveURL(RUN_CHECK);
});

test('the map groups: a container folds to a card with its count, opens again, and Show all', async ({
  page,
}) => {
  await page.goto('/w/redis?view=graph&theme=light');
  const canvas = page.getByTestId('graph').getByRole('region', { name: 'System graph' });
  const node = (key: string) => canvas.locator(`[data-atlas-key="${key}"]`);
  await expect(node('component.rdb')).toBeVisible();
  await expect(node('component.aof')).toBeVisible();

  await canvas.getByRole('button', { name: 'Collapse Persistence' }).click();
  await expect(page).toHaveURL(/[?&]open=/);
  await expect(node('component.rdb')).toHaveCount(0);
  await expect(node('component.persistence')).toHaveAttribute('aria-label', /2 components/);
  await expect(node('component.persistence')).toContainText('2 components');
  await page.screenshot({ path: 'e2e/artifacts/graph-grouped.png' });

  await canvas.getByRole('button', { name: 'Expand Persistence' }).click();
  await expect(node('component.rdb')).toBeVisible();
  // Back to what the map opens by itself: the URL bare again.
  await expect(page).not.toHaveURL(/[?&]open=/);

  await canvas.getByRole('button', { name: 'Collapse Persistence' }).click();
  await expect(node('component.rdb')).toHaveCount(0);
  await page.getByRole('button', { name: 'Show all', exact: true }).click();
  await expect(page).toHaveURL(/[?&]open=all/);
  await expect(node('component.rdb')).toBeVisible();
  await fits(page);
});

test('the map pans and zooms: wheel, +/−, Fit, Reset, and a drag from a node never selects it', async ({
  page,
}) => {
  await page.goto('/w/self?view=graph&theme=light');
  const canvas = page.getByTestId('graph').getByRole('region', { name: 'System graph' });
  const zoom = page.getByRole('toolbar', { name: 'Zoom' });
  const engine = canvas.locator('[data-atlas-key="component.ael_engine"]');
  await expect(engine).toBeVisible();
  const percent = async () =>
    Number.parseInt(((await zoom.textContent()) ?? '').replace(/\D+/g, ' ').trim(), 10);
  const initial = await percent();

  const box = await canvas.boundingBox();
  if (box === null) throw new Error('no canvas');
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -300);
  await expect.poll(percent).toBeGreaterThan(initial);
  await zoom.getByRole('button', { name: 'Reset' }).click();
  await expect.poll(percent).toBe(initial);
  await zoom.getByRole('button', { name: 'Zoom out' }).click();
  await expect.poll(percent).toBeLessThan(initial);
  await zoom.getByRole('button', { name: 'Zoom in' }).click();
  await expect.poll(percent).toBe(initial);
  await zoom.getByRole('button', { name: 'Fit' }).click();
  await expect.poll(percent).toBeLessThanOrEqual(initial);
  await zoom.getByRole('button', { name: 'Reset' }).click();
  await expect.poll(percent).toBe(initial);
  // Once its eased move has settled.
  await page.waitForTimeout(400);

  const before = await engine.boundingBox();
  if (before === null) throw new Error('no node');
  await page.mouse.move(before.x + 20, before.y + 10);
  await page.mouse.down();
  await page.mouse.move(before.x + 120, before.y + 60, { steps: 6 });
  await page.mouse.up();
  const after = await engine.boundingBox();
  expect(Math.round((after?.x ?? 0) - before.x)).toBe(100);
  expect(Math.round((after?.y ?? 0) - before.y)).toBe(50);
  await expect(page).not.toHaveURL(/[?&]at=/);
});

test('a line link opens the live source whole, its anchor banded with its entity', async ({
  page,
  request,
}) => {
  const key = 'invariant.readonly_spec';
  const envelope = await (
    await request.get(`/api/w/self/context?key=${key}&max_tokens=0&snippets=false`)
  ).json();
  const anchor = envelope.resolved_anchors.find(
    (a: { entity: { kind: string; id: string } }) => `${a.entity.kind}.${a.entity.id}` === key,
  );
  expect(anchor).toBeDefined();
  // The pane reads only once the graph, the contract and every slice have arrived, one after
  // another. Wait for the last slice, under the test's timeout rather than an assertion's.
  const { total } = await (
    await request.get(`/api/w/self/source?file=${encodeURIComponent(anchor.file)}&start=1&end=1`)
  ).json();
  const sources: string[] = [];
  page.on('request', (r) => {
    if (r.url().includes('/api/w/self/source?')) sources.push(new URL(r.url()).search);
  });
  const whole = page.waitForResponse(
    async (r) => r.url().includes('/api/w/self/source?') && (await r.json()).end === total,
  );
  await page.goto(
    `/w/self/file/${anchor.file}?theme=light#L${anchor.start_line}-L${anchor.end_line}`,
  );
  expect((await whole).ok()).toBe(true);
  const doc = page.getByTestId('document');
  const pane = doc.getByTestId('source-pane');
  await expect(pane.locator(`[data-line="${anchor.start_line}"]`)).toBeInViewport();
  await expect(pane.locator(`[data-line="${anchor.start_line}"]`)).toHaveAttribute(
    'data-selected',
    'true',
  );
  const band = pane.locator(`[data-anchor="${anchor.qualified}"]`);
  await expect(band).toBeVisible();
  await expect(band).toHaveAttribute('data-anchor-kind', /^(code|verifier|label)$/);
  await expect(band.locator('[data-ref]').first()).toBeVisible();
  // Slices of at most 400 lines, the first learning the total.
  expect(sources[0]).toContain('start=1&end=400');
  await fits(page);
});

test('the File grouping is the workspace tree: filter, open, and the file stays selected', async ({
  page,
}) => {
  await page.goto('/w/self?order=file&theme=light');
  const files = page.getByRole('navigation', { name: 'Files' });
  await files.getByPlaceholder('Filter files').fill('ael-model/src/lib.rs');
  const row = files.getByRole('treeitem', { name: 'lib.rs', exact: true });
  await row.click();
  await expect(page).toHaveURL(/\/w\/self\/file\/crates\/ael-model\/src\/lib\.rs\?/);
  await expect(row).toHaveAttribute('aria-selected', 'true');
  // Facet and Component keep the entity tree.
  await page.getByRole('button', { name: 'By component' }).click();
  await expect(page.getByRole('navigation', { name: 'Entities' })).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Files' })).toHaveCount(0);
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  // The controls are one sideways-scrolling strip, not three stacked rows eating the map.
  test('the System map toolbar stays one compact strip and nothing spills sideways', async ({
    page,
  }) => {
    await page.goto('/w/self?view=graph&theme=light');
    const toolbar = page.getByTestId('map-toolbar');
    await expect(toolbar).toBeVisible();
    const box = await toolbar.boundingBox();
    if (box === null) throw new Error('no toolbar');
    expect(box.height).toBeLessThanOrEqual(68);
    const row = page.getByTestId('map-toolbar-row');
    const strip = await row.evaluate((el) => ({
      rows: el.scrollHeight,
      tall: el.clientHeight,
      scrollable: el.scrollWidth > el.clientWidth,
      sideways: document.documentElement.scrollWidth - window.innerWidth,
    }));
    expect(strip.rows).toBeLessThanOrEqual(strip.tall + 1);
    expect(strip.scrollable).toBe(true);
    expect(strip.sideways).toBe(0);
    await fits(page);
  });

  // Taps only: a mouse click would leave a cursor behind that hovers whatever scrolls under it.
  test('the map pinches, a wobbly tap selects into the sheet, and a flow numbers its steps', async ({
    page,
  }) => {
    await page.goto('/w/self?view=graph&theme=light');
    const graph = page.getByTestId('graph');
    const canvas = graph.getByRole('region', { name: 'System graph' });
    const zoom = page.getByRole('toolbar', { name: 'Zoom' });
    const engine = canvas.locator('[data-atlas-key="component.ael_engine"]');
    await expect(engine).toBeVisible();
    const percent = async () =>
      Number.parseInt(((await zoom.textContent()) ?? '').replace(/\D+/g, ' ').trim(), 10);
    const initial = await percent();
    expect(initial).toBeGreaterThanOrEqual(92);
    const cdp = await page.context().newCDPSession(page);
    const touch = (
      type: 'touchStart' | 'touchMove' | 'touchEnd',
      points: { x: number; y: number }[],
    ) =>
      cdp.send('Input.dispatchTouchEvent', {
        type,
        touchPoints: points.map((p, id) => ({ x: p.x, y: p.y, id })),
      });

    // Two fingers spreading apart zoom in.
    const box = await canvas.boundingBox();
    if (box === null) throw new Error('no canvas');
    const cx = box.x + box.width / 2;
    const cy = box.y + box.height / 2;
    await touch('touchStart', [
      { x: cx - 30, y: cy },
      { x: cx + 30, y: cy },
    ]);
    for (let d = 40; d <= 90; d += 10) {
      await touch('touchMove', [
        { x: cx - d, y: cy },
        { x: cx + d, y: cy },
      ]);
    }
    await touch('touchEnd', []);
    await expect.poll(percent).toBeGreaterThan(initial);
    await fits(page);
    await zoom.getByRole('button', { name: 'Reset' }).tap();

    // A tap that travels 8px is still a tap: the node selected, its card in the sheet.
    await engine.scrollIntoViewIfNeeded();
    const node = await engine.boundingBox();
    if (node === null) throw new Error('no node');
    const tx = node.x + 24;
    const ty = node.y + node.height / 2;
    await touch('touchStart', [{ x: tx, y: ty }]);
    await touch('touchMove', [{ x: tx + 8, y: ty }]);
    await touch('touchEnd', []);
    await expect(page).toHaveURL(param('at', 'component.ael_engine'));
    const card = graph.locator('[data-map-card="component.ael_engine"]');
    await expect(card).toBeVisible();
    await fits(page);
    await card.getByRole('button', { name: 'Clear selection' }).tap();
    await expect(page).not.toHaveURL(/[?&]at=/);

    // A flow tapped on the cross-cutting rail numbers its steps on the map.
    await graph.getByRole('button', { name: 'Cross-cutting' }).tap();
    await graph.getByRole('link', { name: /^Check pipeline, flow/ }).tap();
    await expect(page).toHaveURL(param('at', 'flow.check_pipeline'));
    await expect(canvas.locator('[data-atlas-key="component.ael_kcl"]')).toHaveAttribute(
      'aria-label',
      /step 1/,
    );
    await expect(canvas.locator('[data-atlas-key="component.ael_ast"]')).toHaveAttribute(
      'aria-label',
      /step 3/,
    );
    await page.screenshot({ path: 'e2e/artifacts/graph-phone.png' });
  });

  test('the Explorer opens as a drawer over the page and closes back to it', async ({ page }) => {
    await page.goto('/w/self/e/component.ael_ast?theme=light');
    const doc = page.getByTestId('document');
    await expect(doc.getByRole('heading', { level: 1, name: 'AEL AST' })).toBeVisible();
    await page.getByRole('button', { name: 'Open explorer' }).tap();
    const drawer = page.getByRole('dialog', { name: 'Explorer' });
    await expect(drawer.getByRole('navigation', { name: 'Entities' })).toBeVisible();
    await drawer.getByRole('button', { name: 'Close explorer' }).tap();
    await expect(drawer).toHaveCount(0);
    await expect(doc.getByRole('heading', { level: 1, name: 'AEL AST' })).toBeVisible();
  });

  test('in the drawer, the File grouping opens a file and the drawer closes on it', async ({
    page,
  }) => {
    await page.goto('/w/self?order=file&theme=light');
    await page.getByRole('button', { name: 'Open explorer' }).tap();
    const drawer = page.getByRole('dialog', { name: 'Explorer' });
    const files = drawer.getByRole('navigation', { name: 'Files' });
    await files.getByPlaceholder('Filter files').fill('ael-model/src/lib.rs');
    const row = files.getByRole('treeitem', { name: 'lib.rs', exact: true });
    await row.tap();
    await expect(drawer).toHaveCount(0);
    await expect(page).toHaveURL(/\/w\/self\/file\/crates\/ael-model\/src\/lib\.rs\?/);
    await expect(page.getByTestId('edit-contract')).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  });

  test('the document: no margin, a title opens its grounding in a sheet with a close', async ({
    page,
  }) => {
    await page.goto(
      `/w/self?view=read&theme=light&at=${encodeURIComponent('component.ael_model')}`,
    );
    const passage = page.locator('[id="item-component.ael_model"]');
    await expect(passage).toBeInViewport();
    await expect(page.getByRole('complementary', { name: 'Margin' })).toHaveCount(0);
    await fits(page);
    await passage.getByRole('button').first().tap();
    const sheet = page.getByRole('dialog', { name: /grounding$/ });
    await expect(sheet.locator('[data-grounding="component.ael_model"]')).toBeVisible();
    await page.screenshot({ path: 'e2e/artifacts/document-phone-sheet.png' });
    await sheet.getByRole('button', { name: 'Close', exact: true }).tap();
    await expect(sheet).toHaveCount(0);
  });

  test('a finger scrolls the page', async ({ page }) => {
    await page.goto('/w/self/e/component.ael_ast?theme=light');
    await expect(page.getByRole('heading', { level: 1, name: 'AEL AST' })).toBeVisible();
    const cdp = await page.context().newCDPSession(page);
    const at = (t: number) => [{ x: 200, y: 600 - 300 * t, id: 0 }];
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(0) });
    for (let i = 1; i <= 10; i++) {
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at(i / 10) });
    }
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect
      .poll(() => page.locator('#page').evaluate((el) => el.scrollTop))
      .toBeGreaterThan(0);
    await fits(page);
  });

  test('the boundaries stack as a list, the notes inline, the rest folded', async ({ page }) => {
    await page.goto('/w/self/e/component.ael_model?theme=light');
    const boundaries = page.getByRole('region', { name: 'Boundaries of AEL Model' });
    await expect(boundaries.getByRole('link', { name: 'AEL AST', exact: true })).toBeVisible();
    await expect(boundaries.getByText('per', { exact: true }).first()).toBeVisible();
    await expect(boundaries.getByRole('link', { name: 'Tree-sitter', exact: true })).toHaveCount(0);
    await boundaries.getByRole('button', { name: '2 more: forbids' }).tap();
    await expect(boundaries.getByRole('link', { name: 'Tree-sitter', exact: true })).toBeVisible();
    await fits(page);
  });
});
