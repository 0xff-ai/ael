import { spawn } from 'node:child_process';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import {
  aelBin,
  FIXTURE_WORKSPACES,
  fixtureWorkspaceArgs,
  repoRoot,
} from '../../scripts/engine.ts';
import { runAllScenarios } from '../../scripts/scenarios.ts';

/** The workspaces whose live captures every test reads. */
export const WORKSPACES = ['self', ...FIXTURE_WORKSPACES] as const;

const REASONED: Record<string, readonly string[]> = {
  self: [
    'operation.run_check',
    'component.ael_engine',
    'state.engine_session',
    'decision.layered_workspace',
    'tradeoff.in_memory_rebuild_vs_incremental_cache',
  ],
  redis: [
    'operation.bgsave_cmd',
    'state.rdb_child',
    'flow.command_lifecycle',
    'invariant.aof_always_durable',
  ],
};

function startServer(root: string, stateDir: string) {
  const child = spawn(
    aelBin(root),
    [
      ...['--root', root, 'serve', '--host', '127.0.0.1', '--port', '0', '--api-only'],
      ...fixtureWorkspaceArgs(root),
    ],
    {
      stdio: ['ignore', 'pipe', 'pipe'],
      // A private state dir keeps this server's socket, lock, and metadata away from the
      // per-worktree directory a developer's daemon for the same checkout uses: sharing it would
      // replace (and stop) that daemon as a binary-mismatched server.
      env: { ...process.env, AEL_NO_DAEMON: '1', XDG_STATE_HOME: stateDir },
    },
  );

  const exited = new Promise<void>((resolve) => {
    child.once('close', () => resolve());
  });

  const ready = new Promise<string>((resolve, reject) => {
    let stderr = '';
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) {
        return;
      }
      settled = true;
      reject(new Error(`Timed out waiting for ael serve to listen. stderr:\n${stderr}`));
    }, 15_000);

    child.once('error', (err) => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      reject(err);
    });

    child.once('close', (code) => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      reject(new Error(`ael serve exited (${code}) before listening. stderr:\n${stderr}`));
    });

    child.stderr.setEncoding('utf8');
    child.stderr.on('data', (chunk: string) => {
      stderr += chunk;
      if (settled) {
        return;
      }
      const match = /ael serve listening on (http:\/\/[^\s]+)/.exec(stderr);
      if (match?.[1]) {
        settled = true;
        clearTimeout(timer);
        resolve(match[1]);
      }
    });
  });

  return { child, exited, ready };
}

async function capture(baseUrl: string, endpoint: string, dest: string): Promise<void> {
  const res = await fetch(`${baseUrl}${endpoint}`);
  const body = await res.text();
  if (!res.ok) {
    throw new Error(`GET ${endpoint} returned ${res.status}: ${body}`);
  }
  mkdirSync(dirname(dest), { recursive: true });
  writeFileSync(dest, body);
}

export default async function setup() {
  const root = repoRoot();
  const tmpDir = realpathSync(mkdtempSync(join(tmpdir(), 'ael-vitest-live-')));
  // Keep Unix socket paths well under macOS's 104-byte sun_path limit (`tmpdir()` is long on macOS).
  const stateBase = process.platform === 'win32' ? tmpdir() : '/tmp';
  const stateDir = realpathSync(mkdtempSync(join(stateBase, 'ael-s-')));
  const server = startServer(root, stateDir);

  const stop = async () => {
    server.child.kill('SIGTERM');
    await server.exited;
    rmSync(stateDir, { recursive: true, force: true });
  };

  try {
    const baseUrl = await server.ready;

    const endpoints: { endpoint: string; out: string }[] = [];
    for (const ws of WORKSPACES) {
      endpoints.push(
        { endpoint: `/api/w/${ws}/graph`, out: `${ws}/graph.json` },
        { endpoint: `/api/w/${ws}/map`, out: `${ws}/map.json` },
        { endpoint: `/api/w/${ws}/check`, out: `${ws}/check.json` },
      );
    }
    for (const [ws, keys] of Object.entries(REASONED)) {
      for (const key of keys) {
        const encoded = encodeURIComponent(key);
        endpoints.push(
          { endpoint: `/api/w/${ws}/history/${encoded}`, out: `${ws}/history/${key}.json` },
          { endpoint: `/api/w/${ws}/context/${encoded}`, out: `${ws}/context/${key}.json` },
        );
      }
    }
    endpoints.push(
      // The context and the diff as the CLI prints them (`review/markdown.live.test.ts`).
      {
        endpoint: '/api/w/self/context/operation.run_check?scope=essential&format=markdown',
        out: 'self/rendered/inspect.json',
      },
      {
        endpoint:
          '/api/w/self/context/operation.run_check?scope=full&snippets=false&format=markdown',
        out: 'self/rendered/inspect-full.json',
      },
      { endpoint: '/api/w/self/diff?format=markdown', out: 'self/rendered/diff.json' },
    );

    await Promise.all([
      Promise.all(endpoints.map((e) => capture(baseUrl, e.endpoint, join(tmpDir, e.out)))),
      runAllScenarios(join(tmpDir, 'scenarios')),
    ]);

    process.env.AEL_LIVE_CAPTURES = tmpDir;
  } catch (err) {
    await stop();
    rmSync(tmpDir, { recursive: true, force: true });
    throw err;
  }

  return async () => {
    await stop();
    rmSync(tmpDir, { recursive: true, force: true });
  };
}
