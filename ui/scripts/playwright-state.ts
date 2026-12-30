// A private `$XDG_STATE_HOME` for the Playwright run's `ael serve`: the CLI puts its socket,
// lock, and metadata in `$XDG_STATE_HOME/ael/daemons/<worktree hash>`, so sharing the developer's
// own state dir would make the test server replace (and stop) their daemon for this checkout.
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const ENV = 'AEL_PLAYWRIGHT_STATE_DIR';

/**
 * Make this run's state dir (0700, outside the repository) and publish it for
 * `removeStateDir`. The path travels through the environment because Playwright loads the
 * teardown module separately from the config.
 */
export function createStateDir(): string {
  // Keep Unix socket paths well under macOS's 104-byte sun_path limit (`tmpdir()` is long on macOS).
  const stateBase = process.platform === 'win32' ? tmpdir() : '/tmp';
  const dir = mkdtempSync(join(stateBase, 'ael-p-'));
  process.env[ENV] = dir;
  return dir;
}

/** Remove the state dir `createStateDir` made, with the socket and files inside it. */
export function removeStateDir(): void {
  const dir = process.env[ENV];
  if (dir === undefined) {
    return;
  }
  delete process.env[ENV];
  rmSync(dir, { recursive: true, force: true });
}

/** Playwright's `globalTeardown` (`ui/playwright.config.ts`): remove this run's state dir. */
export default removeStateDir;
