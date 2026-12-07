import { defineConfig, devices } from '@playwright/test';

const port = 5374;
const baseURL = `http://127.0.0.1:${port}/ael/`;

export default defineConfig({
  testDir: 'e2e',
  testMatch: '**/pages.spec.ts',
  outputDir: 'e2e/artifacts/pages',
  use: {
    ...devices['Desktop Chrome'],
    viewport: { width: 1440, height: 900 },
    baseURL,
    trace: 'on',
  },
  webServer: {
    command: `VITE_STATIC_DEMO=1 VITE_BASE_PATH=/ael/ vite preview --outDir dist-pages --host 127.0.0.1 --port ${port} --strictPort`,
    url: baseURL,
    reuseExistingServer: false,
  },
});
