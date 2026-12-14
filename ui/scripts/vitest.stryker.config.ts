import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import { UNIT_TEST_CONFIG } from './vitestProjects.ts';

const uiRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');

// Pure unit and property tests only (no globalSetup, no files importing src/testing/live.ts).
export default defineConfig({
  root: uiRoot,
  test: {
    ...UNIT_TEST_CONFIG,
    environment: 'node',
    testTimeout: 30_000,
  },
});
