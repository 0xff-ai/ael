import { spawn } from 'node:child_process';
import { existsSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

interface AelResult {
  code: number;
  stdout: string;
  stderr: string;
}

export function repoRoot(): string {
  return realpathSync(join(dirname(fileURLToPath(import.meta.url)), '..', '..'));
}

/** The spec-only test fixtures, each served beside `self` under its directory name. */
export const FIXTURE_WORKSPACES = ['redis', 'sqlite', 'kubernetes', 'stripe'] as const;

export function fixtureSpec(root: string, name: (typeof FIXTURE_WORKSPACES)[number]): string {
  return join(root, 'crates/ael-testkit/fixtures/specs', name);
}

/** `ael serve` arguments that add every fixture workspace. */
export function fixtureWorkspaceArgs(root: string): string[] {
  return FIXTURE_WORKSPACES.flatMap((name) => [
    '--workspace',
    `${name}=${fixtureSpec(root, name)}`,
  ]);
}

function newestSource(root: string): { path: string; mtimeMs: number } {
  let newest = { path: '', mtimeMs: 0 };
  const visit = (path: string) => {
    if (!existsSync(path)) {
      return;
    }
    const stat = statSync(path);
    if (stat.isDirectory()) {
      for (const entry of readdirSync(path, { withFileTypes: true })) {
        if (entry.name === 'tests' || entry.name === 'tests.rs' || entry.name === '.gen') {
          continue;
        }
        visit(join(path, entry.name));
      }
      return;
    }
    if (stat.mtimeMs > newest.mtimeMs) {
      newest = { path, mtimeMs: stat.mtimeMs };
    }
  };

  for (const top of [
    'Cargo.toml',
    'Cargo.lock',
    'rust-toolchain.toml',
    'schema',
    'handbook',
    'skills/',
    'npm/pi-ael/ael.ts',
  ]) {
    visit(join(root, top));
  }
  const cratesDir = join(root, 'crates');
  if (existsSync(cratesDir)) {
    for (const crate of readdirSync(cratesDir, { withFileTypes: true })) {
      if (!crate.isDirectory() || crate.name === 'ael-testkit') {
        continue;
      }
      visit(join(cratesDir, crate.name, 'Cargo.toml'));
      visit(join(cratesDir, crate.name, 'src'));
      visit(join(cratesDir, crate.name, 'queries'));
      visit(join(cratesDir, crate.name, 'templates'));
    }
  }
  return newest;
}

export function aelBin(root: string): string {
  if (process.env.AEL_BIN) {
    if (!existsSync(process.env.AEL_BIN)) {
      throw new Error(`AEL_BIN does not exist: ${process.env.AEL_BIN}`);
    }
    return process.env.AEL_BIN;
  }

  const candidates = [join(root, 'target', 'release', 'ael'), join(root, 'target', 'debug', 'ael')]
    .filter((p) => existsSync(p))
    .map((p) => ({ path: p, mtimeMs: statSync(p).mtimeMs }))
    .sort((a, b) => b.mtimeMs - a.mtimeMs);

  const chosen = candidates[0];
  if (!chosen) {
    throw new Error(
      'No ael binary found under target/; run `cargo build --bin ael` or set AEL_BIN',
    );
  }

  const src = newestSource(root);
  if (src.mtimeMs > chosen.mtimeMs) {
    throw new Error(
      `${relative(root, chosen.path)} is older than ${relative(root, src.path)}; rebuild with \`cargo build --bin ael\` or set AEL_BIN`,
    );
  }
  return chosen.path;
}

export function runAel(root: string, args: readonly string[]): Promise<AelResult> {
  // CI exports `AEL_BASE`, which names a revision scratch repositories lack.
  const { AEL_BASE: _, ...env } = process.env;
  return new Promise((resolve, reject) => {
    const child = spawn(aelBin(repoRoot()), ['--root', root, ...args], {
      env: { ...env, AEL_NO_DAEMON: '1' },
      stdio: ['ignore', 'pipe', 'pipe'],
      timeout: 60_000,
    });
    let stdout = '';
    let stderr = '';
    child.stdout.setEncoding('utf8');
    child.stderr.setEncoding('utf8');
    child.stdout.on('data', (chunk: string) => {
      stdout += chunk;
    });
    child.stderr.on('data', (chunk: string) => {
      stderr += chunk;
    });
    child.on('error', reject);
    child.on('close', (code) => {
      resolve({ code: code ?? 1, stdout, stderr });
    });
  });
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function mapRevisionExports(text: string, root: string): string {
  const candidates = [...new Set([realpathSync(tmpdir()), tmpdir()])];
  let out = text;
  for (const tmp of candidates) {
    const pattern = new RegExp(`${escapeRegExp(tmp)}/\\.tmp[^/\\\\"'\\s]+`, 'g');
    out = out.replace(pattern, root);
  }
  return out;
}

function relativize<T>(json: T, root: string): T {
  const realRoot = existsSync(root) ? realpathSync(root) : root;
  const roots = [...new Set([realRoot, root])];

  const walk = (value: unknown): unknown => {
    if (typeof value === 'string') {
      let rewritten = mapRevisionExports(value, root);
      for (const rootDir of roots) {
        rewritten = rewritten.replaceAll(`${rootDir}/`, '');
        if (rewritten === rootDir) {
          rewritten = '.';
        }
      }
      return rewritten;
    }
    if (Array.isArray(value)) {
      return value.map(walk);
    }
    if (value !== null && typeof value === 'object') {
      const out: Record<string, unknown> = {};
      for (const [key, child] of Object.entries(value)) {
        out[key] = walk(child);
      }
      return out;
    }
    return value;
  };

  return walk(json) as T;
}

export function engineJson(stdout: string, root: string): unknown {
  return relativize(JSON.parse(stdout) as unknown, root);
}
