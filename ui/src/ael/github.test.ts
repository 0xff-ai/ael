import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  fetchGithubSpecFiles,
  formatGithubWorkspace,
  GithubFetchError,
  isGithubWorkspace,
  parseGithubWorkspace,
  resolveGithubRef,
  SHA_PATTERN,
} from './github';

describe('GitHub SHA-256 support', () => {
  const sha1 = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';
  const sha256 = 'a1b2c3d4e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abcdef';

  it('accepts both 40-char SHA-1 and 64-char SHA-256 workspace IDs', () => {
    for (const sha of [sha1, sha256]) {
      expect(SHA_PATTERN.test(sha)).toBe(true);
      const commit = { owner: '0xff-ai', repo: 'ael', sha };
      const id = formatGithubWorkspace(commit);
      expect(isGithubWorkspace(id)).toBe(true);
      expect(parseGithubWorkspace(id)).toEqual(commit);
    }
  });

  it('rejects non-standard SHA lengths', () => {
    for (const bad of [`${sha1}0`, sha256.slice(0, 63), `${sha256}0`]) {
      expect(SHA_PATTERN.test(bad)).toBe(false);
      expect(parseGithubWorkspace(`gh-${bad}-0xff-ai_ael`)).toBeUndefined();
    }
  });
});

const COMMIT = { owner: '0xff-ai', repo: 'ael', sha: 'a'.repeat(40) };

/** The Git Trees API answers one JSON body; every later call is a raw file fetch. */
function stubTree(body: unknown) {
  const fetch = vi.fn(async () => Response.json(body));
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

/** Answers the tree request with `tree` and each raw file request with `raw(path, init)`. */
function stubSpec(
  tree: { path: string; size?: number; mode?: string }[],
  raw: (path: string, init?: RequestInit) => Promise<Response>,
) {
  const requested: string[] = [];
  vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    if (url.startsWith('https://api.github.com/')) {
      return Response.json({ tree: tree.map((entry) => ({ ...entry, type: 'blob' })) });
    }
    const path = url.slice(url.indexOf('.ael/'));
    requested.push(path);
    return raw(path, init);
  });
  return requested;
}

async function captureError(run: () => Promise<unknown>): Promise<GithubFetchError> {
  const error = await run().then(
    () => undefined,
    (reason: unknown) => reason,
  );
  expect(error).toBeInstanceOf(GithubFetchError);
  if (!(error instanceof GithubFetchError)) {
    throw new Error('expected a GithubFetchError');
  }
  return error;
}

describe('GitHub spec tree', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('refuses a truncated tree even when it lists .ael/kcl.mod', async () => {
    const fetch = stubTree({
      truncated: true,
      tree: [
        { path: '.ael/kcl.mod', type: 'blob' },
        { path: '.ael/system.k', type: 'blob' },
      ],
    });

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error.code).toBe('github_truncated');
    expect(error.status).toBe(502);
    expect(error.message).toContain('truncated');
    // Only the listing is read: nothing is fetched from raw.githubusercontent.com.
    expect(fetch).toHaveBeenCalledOnce();
  });

  it('reports missing_spec for a complete tree without .ael/kcl.mod', async () => {
    stubTree({
      truncated: false,
      tree: [
        { path: 'README.md', type: 'blob' },
        { path: '.ael/README.md', type: 'blob' },
      ],
    });

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error.code).toBe('missing_spec');
    expect(error.status).toBe(404);
  });

  it('reports github_error when the tree response carries no file list', async () => {
    stubTree({ truncated: false });

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error.code).toBe('github_error');
    expect(error.status).toBe(502);
  });

  it('rejects negative or fractional entry sizes in the tree response', async () => {
    for (const size of [-1, 1.5]) {
      stubTree({ truncated: false, tree: [{ path: '.ael/kcl.mod', type: 'blob', size }] });
      expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
        status: 502,
        code: 'github_error',
      });
    }
  });
});

describe('GitHub HTTP and transport failures', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it.each([
    [404, {}, 404, 'github_not_found'],
    [403, { 'x-ratelimit-remaining': '0' }, 429, 'github_rate_limit'],
    [403, { 'retry-after': '60' }, 429, 'github_rate_limit'],
    [403, {}, 403, 'github_error'],
    [429, {}, 429, 'github_rate_limit'],
    [500, {}, 500, 'github_error'],
  ])(
    'classifies HTTP %i consistently across API and raw requests',
    async (http, headers, status, code) => {
      vi.stubGlobal('fetch', async () => new Response('{}', { status: http, headers }));
      expect(await captureError(() => resolveGithubRef('0xff-ai', 'ael', 'main'))).toMatchObject({
        status,
        code,
      });

      stubSpec([{ path: '.ael/kcl.mod' }], async () => new Response('', { status: http, headers }));
      expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
        status,
        code,
      });
    },
  );

  it('classifies network errors and non-JSON API responses', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('Failed to fetch');
    });
    expect(await captureError(() => resolveGithubRef('0xff-ai', 'ael', 'main'))).toMatchObject({
      status: 502,
      code: 'github_network',
    });

    vi.stubGlobal('fetch', async () => new Response('<!doctype html>'));
    expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
      status: 502,
      code: 'github_error',
    });
  });
});

describe('GitHub spec files', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('fetches spec files, skips symlinks, and enforces bounded concurrency', async () => {
    const paths = ['.ael/kcl.mod', ...Array.from({ length: 24 }, (_, i) => `.ael/${i}.k`)];
    let inFlight = 0;
    let peak = 0;
    const requested = stubSpec(
      [...paths.map((path) => ({ path })), { path: '.ael/link.k', mode: '120000' }],
      async (path) => {
        peak = Math.max(peak, ++inFlight);
        await new Promise((resolve) => setTimeout(resolve));
        inFlight--;
        return new Response(path);
      },
    );

    const files = await fetchGithubSpecFiles(COMMIT);

    expect(requested.sort()).toEqual(paths.sort());
    expect(Object.keys(files).sort()).toEqual(paths.sort());
    expect(peak).toBeGreaterThan(1);
    expect(peak).toBeLessThanOrEqual(8);
  });

  it('enforces the 5 MiB cap before download, from Content-Length, and while streaming', async () => {
    const mib = 1024 * 1024;

    // Tree metadata cap: no raw file fetch starts.
    const requested = stubSpec(
      [
        { path: '.ael/kcl.mod', size: 3 * mib },
        { path: '.ael/system.k', size: 2 * mib + 1 },
      ],
      async () => new Response(''),
    );
    expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
      status: 413,
      code: 'spec_too_large',
    });
    expect(requested).toEqual([]);

    // Content-Length cap: cancels stream before pulling any chunk.
    let pulled = false;
    let cancelled = false;
    stubSpec([{ path: '.ael/kcl.mod' }], async () => {
      const body = new ReadableStream(
        {
          pull: () => {
            pulled = true;
          },
          cancel: () => {
            cancelled = true;
          },
        },
        { highWaterMark: 0 },
      );
      return new Response(body, { headers: { 'content-length': String(5 * mib + 1) } });
    });
    expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
      status: 413,
      code: 'spec_too_large',
    });
    expect({ pulled, cancelled }).toEqual({ pulled: false, cancelled: true });

    // Streaming cap without Content-Length: cancels once total exceeds 5 MiB.
    let chunks = 0;
    cancelled = false;
    stubSpec([{ path: '.ael/kcl.mod' }], async () => {
      const body = new ReadableStream<Uint8Array>({
        pull: (controller) => {
          chunks++;
          controller.enqueue(new Uint8Array(mib));
          if (chunks >= 20) {
            controller.close();
          }
        },
        cancel: () => {
          cancelled = true;
        },
      });
      return new Response(body);
    });
    expect(await captureError(() => fetchGithubSpecFiles(COMMIT))).toMatchObject({
      status: 413,
      code: 'spec_too_large',
    });
    expect(cancelled).toBe(true);
    expect(chunks).toBeLessThan(10);
  });

  it('aborts in-flight siblings and stops queueing after the first failure', async () => {
    const signals: AbortSignal[] = [];
    const requested = stubSpec(
      ['.ael/kcl.mod', ...Array.from({ length: 40 }, (_, i) => `.ael/${i}.k`)].map((path) => ({
        path,
      })),
      async (path, init) => {
        if (path === '.ael/kcl.mod') {
          return new Response('', { status: 500 });
        }
        if (init?.signal != null) {
          signals.push(init.signal);
        }
        await new Promise<void>((_resolve, reject) => {
          init?.signal?.addEventListener('abort', () => reject(init.signal?.reason), {
            once: true,
          });
        });
        return new Response(path);
      },
    );

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));
    const started = requested.length;
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(error).toMatchObject({ status: 500, code: 'github_error' });
    expect(started).toBeLessThan(41);
    expect(requested).toHaveLength(started);
    expect(signals.length).toBeGreaterThan(0);
    expect(signals.every((s) => s.aborted)).toBe(true);
  });
});
