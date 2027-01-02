import { mkdtemp, readFile, rm } from 'node:fs/promises';
import type { Server } from 'node:http';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { expect, test } from '@playwright/test';
import { fixtureSpec, repoRoot, runAel } from '../scripts/engine.ts';

// `ael export` on a host that only knows files, below a path it was not told about.
const BASE = '/some/project/';
const TYPES: Record<string, string> = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.wasm': 'application/wasm',
};
let dir: string;
let server: Server;
let site: string;

test.beforeAll(async () => {
  dir = await mkdtemp(join(tmpdir(), 'ael-export-'));
  const root = repoRoot();
  const out = join(dir, 'site');
  // Spec-only fixtures: exporting this whole repository takes a debug build most of a minute.
  const result = await runAel(fixtureSpec(root, 'sqlite'), [
    'export',
    out,
    '--ui-dir',
    join(root, 'ui/e2e/artifacts/dist'),
    '--workspace',
    `redis=${fixtureSpec(root, 'redis')}`,
  ]);
  expect(result.code, result.stderr).toBe(0);
  server = createServer(async (request, response) => {
    const { pathname } = new URL(request.url ?? '/', 'http://localhost');
    const name = pathname === BASE ? 'index.html' : pathname.slice(BASE.length);
    const body = pathname.startsWith(BASE)
      ? await readFile(join(out, name)).catch(() => undefined)
      : undefined;
    response.writeHead(body === undefined ? 404 : 200, {
      'content-type': TYPES[extname(name)] ?? 'application/octet-stream',
    });
    response.end(body);
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const address = server.address();
  if (address === null || typeof address === 'string') {
    throw new Error('no port');
  }
  site = `http://127.0.0.1:${address.port}${BASE}`;
});

test.afterAll(async () => {
  server?.close();
  await rm(dir, { recursive: true, force: true });
});

test('an exported site browses, reloads and switches workspaces from its files alone', async ({
  page,
}) => {
  const failures: string[] = [];
  page.on('console', (message) => {
    if (message.type() === 'error') {
      failures.push(message.text());
    }
  });
  page.on('pageerror', (error) => failures.push(error.message));
  page.on('response', (response) => {
    if (!response.ok() && response.status() !== 304) {
      failures.push(response.url());
    }
  });

  await page.goto(site);
  const map = page.getByTestId('graph');
  const doc = page.getByTestId('document');
  const perspectives = page.getByRole('navigation', { name: 'Perspectives' });
  await expect(map.locator('[data-atlas-key="component.btree"]')).toBeVisible();
  await expect(perspectives.getByRole('link', { name: 'Revision diff' })).toHaveCount(0);
  expect(new URL(page.url()).pathname).toBe(BASE);

  await map.locator('[data-atlas-key="component.btree"]').press('Enter');
  await expect(page).toHaveURL(/#\/w\/self\?view=graph&at=component\.btree$/);
  await perspectives.getByRole('link', { name: 'Overview', exact: true }).click();
  await expect(doc.getByTestId('system-map')).toBeVisible();

  await page.goto(`${site}#/w/self/e/component.btree`);
  const sheet = doc.locator('[data-entity-key="component.btree"]');
  await expect(sheet.getByRole('heading', { level: 1 })).toBeVisible();
  await page.reload();
  await expect(sheet.getByRole('heading', { level: 1 })).toBeVisible();

  // A line link carries its own fragment inside the route's.
  await page.goto(`${site}#/w/self/file/.ael/system.k#L65-L70`);
  const pane = doc.getByTestId('source-pane');
  await expect(pane.locator('[data-selected]').first()).toBeInViewport();
  await doc.getByRole('button', { name: 'Edit contract', exact: true }).click();
  await expect(doc.getByTestId('edit-contract')).toBeVisible();

  await page.getByRole('combobox', { name: 'Workspace' }).click();
  await page.getByRole('option', { name: 'redis', exact: true }).click();
  await expect(page).toHaveURL(/#\/w\/redis/);
  await expect(map).toBeVisible();
  expect(failures).toEqual([]);
});

test('an exported site pins the theme its route names before first paint', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  // Without the app, what is on the page is what index.html decided.
  await page.route('**/assets/*.js', (route) => route.abort());
  const html = page.locator('html');
  await page.goto(`${site}?utm_source=hn#/w/self/file/.ael/system.k?theme=dark#L65-L70`);
  await expect(html).toHaveAttribute('data-theme', 'dark');
  await page.goto('about:blank');
  await page.goto(`${site}?theme=light#/w/self?view=overview`);
  await expect(html).toHaveAttribute('data-theme', 'light');
  await page.goto('about:blank');
  await page.goto(`${site}#/w/self`);
  await expect(html).toHaveAttribute('data-theme', 'light');
});
