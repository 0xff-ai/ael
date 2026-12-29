// A private `$XDG_RUNTIME_DIR` for the Playwright run's `ael serve`: the CLI puts its socket,
// lock, and metadata in `$XDG_RUNTIME_DIR/ael/<worktree hash>`, so sharing the developer's own
// runtime dir would make the test server replace (and stop) their daemon for this checkout.
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const ENV = 'AEL_PLAYWRIGHT_RUNTIME_DIR';

/**
 * Make this run's runtime dir (0700, outside the repository) and publish it for
 * `removeRuntimeDir`. The path travels through the environment because Playwright loads the
 * teardown module separately from the config.
 */
export function createRuntimeDir(): string {
  const dir = mkdtempSync(join(tmpdir(), 'ael-playwright-runtime-'));
  process.env[ENV] = dir;
  return dir;
}

/** Remove the runtime dir `createRuntimeDir` made, with the socket and files inside it. */
export function removeRuntimeDir(): void {
  const dir = process.env[ENV];
  if (dir === undefined) {
    return;
  }
  delete process.env[ENV];
  rmSync(dir, { recursive: true, force: true });
}

/** Playwright's `globalTeardown` (`ui/playwright.config.ts`): remove this run's runtime dir. */
export default removeRuntimeDir;
