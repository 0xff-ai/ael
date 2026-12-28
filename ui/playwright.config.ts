import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig, devices } from '@playwright/test';
import { aelBin, fixtureWorkspaceArgs } from './scripts/engine.ts';
import { createRuntimeDir, removeRuntimeDir } from './scripts/playwright-runtime.ts';

// End-to-end runs against its own production build served directly by the real Rust `ael serve`
// on its own port (never the dev server on 5273), pointed at the real repository.
const ui = dirname(fileURLToPath(import.meta.url));
const root = join(ui, '..');
const bin = aelBin(root);
const PORT = 5373;
const OUT = 'e2e/artifacts/dist';
const EXPORT_SPEC = '**/export.spec.ts';
const BROWSER = { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } };
const fixtures = fixtureWorkspaceArgs(root)
  .map((arg) => `"${arg}"`)
  .join(' ');
// So this run's `ael serve` never shares the per-worktree socket and lock a developer's daemon
// holds. The teardown removes it; the exit hook covers a run that stops earlier.
const runtimeDir = createRuntimeDir();
process.once('exit', removeRuntimeDir);

export default defineConfig({
  testDir: 'e2e',
  globalTeardown: './scripts/playwright-runtime.ts',
  outputDir: 'e2e/artifacts/results',
  reporter: [['list'], ['html', { outputFolder: 'e2e/artifacts/report', open: 'never' }]],
  fullyParallel: true,
  forbidOnly: true,
  workers: process.env.CI ? 4 : undefined,
  // Workers share one server, so a page's requests queue behind the others'. On two cores a context
  // that takes 0.15s alone took 3.6s to appear, too close to the default 5s.
  expect: { timeout: 15_000 },
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    trace: process.env.CI ? 'retain-on-failure' : 'on',
    screenshot: process.env.CI ? 'only-on-failure' : 'on',
  },
  projects: [
    {
      name: 'chromium',
      testIgnore: ['**/pages.spec.ts', EXPORT_SPEC],
      use: BROWSER,
    },
    // Exporting keeps every core busy, which would starve the pages the other tests wait for.
    { name: 'export', testMatch: EXPORT_SPEC, dependencies: ['chromium'], use: BROWSER },
  ],
  webServer: {
    command: `vite build --outDir ${OUT} --emptyOutDir && "${bin}" --root "${root}" serve --host 127.0.0.1 --port ${PORT} --ui-dir "${join(ui, OUT)}" ${fixtures}`,
    // Ready once the check has run: it holds the workspace while it does, so a cold one would
    // keep every worker's first page reading the spec.
    url: `http://127.0.0.1:${PORT}/api/w/self/check`,
    reuseExistingServer: false,
    timeout: 120_000,
    env: { ...(process.env as Record<string, string>), XDG_RUNTIME_DIR: runtimeDir },
  },
});
