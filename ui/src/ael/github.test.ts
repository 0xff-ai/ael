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
  const fetch = vi.fn(async () => ({ ok: true, status: 200, json: async () => body }));
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

async function captureError(run: () => Promise<unknown>): Promise<GithubFetchError> {
  const error = await run().then(
    () => undefined,
    (reason: unknown) => reason,
  );
  expect(error).toBeInstanceOf(GithubFetchError);
  if (!(error instanceof GithubFetchError)) throw new Error('expected a GithubFetchError');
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
});

describe('GitHub API failures', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it.each([
    [404, 404, 'github_not_found', 'Public repository 0xff-ai/ael@main was not found.'],
    [
      403,
      429,
      'github_rate_limit',
      'GitHub API rate limit reached for your browser IP. Try again later.',
    ],
    [
      429,
      429,
      'github_rate_limit',
      'GitHub API rate limit reached for your browser IP. Try again later.',
    ],
    [500, 500, 'github_error', 'GitHub returned 500 while resolving 0xff-ai/ael@main.'],
  ])('reports HTTP %i while resolving a ref', async (http, status, code, message) => {
    vi.stubGlobal('fetch', async () => new Response('{}', { status: http }));

    const error = await captureError(() => resolveGithubRef('0xff-ai', 'ael', 'main'));

    expect(error).toMatchObject({ status, code, message });
  });

  it.each([
    [404, 404, 'github_not_found', 'Public repository 0xff-ai/ael at aaaaaaa was not found.'],
    [
      403,
      429,
      'github_rate_limit',
      'GitHub API rate limit reached for your browser IP. Try again later.',
    ],
    [
      429,
      429,
      'github_rate_limit',
      'GitHub API rate limit reached for your browser IP. Try again later.',
    ],
    [500, 500, 'github_error', 'GitHub returned 500 while listing 0xff-ai/ael.'],
  ])('reports HTTP %i while listing files', async (http, status, code, message) => {
    vi.stubGlobal('fetch', async () => new Response('{}', { status: http }));

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error).toMatchObject({ status, code, message });
  });

  it('reports an unreachable GitHub API', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('Failed to fetch');
    });

    for (const run of [
      () => resolveGithubRef('0xff-ai', 'ael', 'main'),
      () => fetchGithubSpecFiles(COMMIT),
    ]) {
      expect(await captureError(run)).toMatchObject({
        status: 502,
        code: 'github_network',
        message: 'Could not reach GitHub: Failed to fetch',
      });
    }
  });

  it('reports a body that is not JSON', async () => {
    vi.stubGlobal('fetch', async () => new Response('<!doctype html><title>Sign in</title>'));

    for (const run of [
      () => resolveGithubRef('0xff-ai', 'ael', 'main'),
      () => fetchGithubSpecFiles(COMMIT),
    ]) {
      expect(await captureError(run)).toMatchObject({
        status: 502,
        code: 'github_error',
        message: 'GitHub returned an invalid response.',
      });
    }
  });
});

/** Answers the tree request with `tree` and each raw file request with `raw(path)`. */
function stubSpec(
  tree: { path: string; size?: number }[],
  raw: (path: string) => Promise<Response>,
) {
  const requested: string[] = [];
  vi.stubGlobal('fetch', async (url: string) => {
    if (url.startsWith('https://api.github.com/')) {
      return Response.json({ tree: tree.map((entry) => ({ ...entry, type: 'blob' })) });
    }
    const path = url.slice(url.indexOf('.ael/'));
    requested.push(path);
    return raw(path);
  });
  return requested;
}

describe('GitHub spec files', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('returns the bytes of every spec file', async () => {
    stubSpec([{ path: '.ael/kcl.mod' }, { path: '.ael/system.k' }], async (path) => {
      return new Response(path);
    });

    const files = await fetchGithubSpecFiles(COMMIT);

    const text = Object.entries(files).map(([path, bytes]) => [
      path,
      new TextDecoder().decode(bytes),
    ]);
    expect(Object.fromEntries(text)).toEqual({
      '.ael/kcl.mod': '.ael/kcl.mod',
      '.ael/system.k': '.ael/system.k',
    });
  });

  it.each([
    [
      'the request',
      async () => {
        throw new TypeError('Failed to fetch');
      },
    ],
    [
      'the body',
      async () =>
        new Response(
          new ReadableStream({
            pull: (controller) => controller.error(new TypeError('Failed to fetch')),
          }),
        ),
    ],
  ])('reports a connection lost during %s of a file', async (_phase, raw) => {
    stubSpec([{ path: '.ael/kcl.mod' }], raw);

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error).toMatchObject({
      status: 502,
      code: 'github_network',
      message: 'Could not reach GitHub: Failed to fetch',
    });
  });

  it('refuses a specification over the size limit before downloading any file', async () => {
    const mebibyte = 1024 * 1024;
    const requested = stubSpec(
      [
        { path: '.ael/kcl.mod', size: 3 * mebibyte },
        { path: '.ael/system.k', size: 2 * mebibyte + 1 },
      ],
      async () => new Response(''),
    );

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error).toMatchObject({ status: 413, code: 'spec_too_large' });
    expect(requested).toEqual([]);
  });

  it('counts the downloaded bytes of files listed without a size', async () => {
    stubSpec(
      [{ path: '.ael/kcl.mod', size: 0 }, { path: '.ael/system.k' }],
      async () => new Response(new Uint8Array(3 * 1024 * 1024)),
    );

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));

    expect(error).toMatchObject({ status: 413, code: 'spec_too_large' });
  });

  it('keeps few downloads in flight and still fetches every file', async () => {
    const paths = ['.ael/kcl.mod', ...Array.from({ length: 199 }, (_, i) => `.ael/${i}.k`)];
    let inFlight = 0;
    let peak = 0;
    stubSpec(
      paths.map((path) => ({ path })),
      async (path) => {
        peak = Math.max(peak, ++inFlight);
        await new Promise((resolve) => setTimeout(resolve));
        inFlight--;
        return new Response(path);
      },
    );

    const files = await fetchGithubSpecFiles(COMMIT);

    expect(Object.keys(files).sort()).toEqual(paths.sort());
    expect(peak).toBeGreaterThan(1);
    expect(peak).toBeLessThanOrEqual(10);
  });

  it('starts no download after the first failure', async () => {
    const requested = stubSpec(
      ['.ael/kcl.mod', ...Array.from({ length: 99 }, (_, i) => `.ael/${i}.k`)].map((path) => ({
        path,
      })),
      async (path) => new Response('', { status: path === '.ael/kcl.mod' ? 500 : 200 }),
    );

    const error = await captureError(() => fetchGithubSpecFiles(COMMIT));
    const started = requested.length;
    await new Promise((resolve) => setTimeout(resolve, 20));

    expect(error).toMatchObject({
      status: 500,
      code: 'github_error',
      message: 'Failed to fetch .ael/kcl.mod from GitHub (500).',
    });
    expect(started).toBeLessThan(100);
    expect(requested).toHaveLength(started);
  });
});
