// Pure GitHub repository URL/workspace-ID helpers and browser-side `.ael/` spec fetcher.
// Uses one GitHub Git Trees API call to discover `.ael/` paths and fetches file contents from
// `raw.githubusercontent.com` (CORS-enabled and outside the GitHub API rate limit).
import pMap from 'p-map';
import { z } from 'zod';
import { ApiError } from './errors';

interface GithubRepository {
  owner: string;
  repo: string;
}

export interface GithubCommit extends GithubRepository {
  sha: string;
}

export const SHA_PATTERN = /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/;
const OWNER_PATTERN = /^(?=.{1,39}$)[a-z0-9]+(?:-[a-z0-9]+)*$/i;
const REPO_PATTERN = /^[a-z0-9_.-]{1,100}$/i;

const MAX_SPEC_FILES = 200;
const MAX_TOTAL_BYTES = 5 * 1024 * 1024;
/** Spec file downloads kept in flight at most. */
const DOWNLOAD_CONCURRENCY = 8;

function parseRepository(owner: string, repo: string): GithubRepository | undefined {
  if (!OWNER_PATTERN.test(owner) || !REPO_PATTERN.test(repo) || /^\.+$/.test(repo)) {
    return undefined;
  }
  return { owner: owner.toLowerCase(), repo: repo.toLowerCase() };
}

/** Encode a pinned GitHub commit into the Workbench's `/w/$ws` workspace ID format. */
export function formatGithubWorkspace({ owner, repo, sha }: GithubCommit): string {
  const escaped = repo.replaceAll('_', '__').replaceAll('.', '_d');
  return `gh-${sha.toLowerCase()}-${owner.toLowerCase()}_${escaped}`;
}

/** Decode a `/w/$ws` GitHub workspace ID back to `{ owner, repo, sha }`, if valid. */
export function parseGithubWorkspace(ws: string): GithubCommit | undefined {
  const match = /^gh-([a-f0-9]{40}(?:[a-f0-9]{24})?)-([a-z0-9-]+)_([a-z0-9_-]+)$/.exec(ws);
  if (!match) {
    return undefined;
  }
  const sha = match[1];
  const owner = match[2];
  const encoded = match[3];
  if (sha === undefined || owner === undefined || encoded === undefined) {
    return undefined;
  }
  const repo = encoded.replace(/__|_d/g, (token) => (token === '__' ? '_' : '.'));
  const parsed = parseRepository(owner, repo);
  if (!parsed) {
    return undefined;
  }
  const commit: GithubCommit = { ...parsed, sha };
  return formatGithubWorkspace(commit) === ws ? commit : undefined;
}

export function isGithubWorkspace(ws: string): boolean {
  return parseGithubWorkspace(ws) !== undefined;
}

/** Human-readable workspace label (`owner/repo` for GitHub workspaces, raw ID otherwise). */
export function workspaceLabel(ws: string): string {
  const commit = parseGithubWorkspace(ws);
  return commit ? `${commit.owner}/${commit.repo}` : ws;
}

/** A GitHub failure, reported like any other backend's (`ApiError`); the subclass names its origin. */
export class GithubFetchError extends ApiError {}

const GithubCommitResponse = z.object({
  sha: z.string().regex(SHA_PATTERN),
});

const GithubTreeEntry = z.object({
  path: z.string().optional(),
  type: z.string().optional(),
  mode: z.string().optional(),
  size: z.number().int().nonnegative().optional(),
});

const GithubTreeResponse = z.object({
  tree: z.array(GithubTreeEntry),
  truncated: z.boolean().optional(),
});

type TreeEntry = z.infer<typeof GithubTreeEntry>;

/** Rethrow a failed request or an interrupted body as a `GithubFetchError`. */
function unreachable(cause: unknown): never {
  if (cause instanceof GithubFetchError) {
    throw cause;
  }
  throw new GithubFetchError(
    502,
    'github_network',
    `Could not reach GitHub: ${cause instanceof Error ? cause.message : String(cause)}`,
  );
}

/** HTTP 429 is always rate-limiting; HTTP 403 is only rate-limiting when GitHub headers say so. */
function isRateLimited(res: Response): boolean {
  if (res.status === 429) {
    return true;
  }
  if (res.status !== 403) {
    return false;
  }
  return res.headers.get('x-ratelimit-remaining') === '0' || res.headers.has('retry-after');
}

async function fetchGithub(
  url: string,
  opts: {
    headers?: HeadersInit;
    signal?: AbortSignal;
    notFound: string;
    onError: (status: number) => string;
  },
): Promise<Response> {
  const res = await fetch(url, { headers: opts.headers, signal: opts.signal }).catch(unreachable);
  if (res.status === 404) {
    throw new GithubFetchError(404, 'github_not_found', opts.notFound);
  }
  if (isRateLimited(res)) {
    throw new GithubFetchError(
      429,
      'github_rate_limit',
      'GitHub API rate limit reached for your browser IP. Try again later.',
    );
  }
  if (!res.ok) {
    throw new GithubFetchError(res.status, 'github_error', opts.onError(res.status));
  }
  return res;
}

/**
 * GET a GitHub API resource as JSON. Rejects with a `GithubFetchError` unless a 2xx carries it;
 * `action` ("resolving a/b@main") names the request in the message of an unexpected status.
 */
async function requestGithubApi(url: string, action: string, notFound: string): Promise<unknown> {
  const res = await fetchGithub(url, {
    headers: { accept: 'application/vnd.github+json' },
    notFound,
    onError: (status) => `GitHub returned ${status} while ${action}.`,
  });
  const text = await res.text().catch(unreachable);
  try {
    return JSON.parse(text) as unknown;
  } catch (cause: unknown) {
    throw new GithubFetchError(502, 'github_error', 'GitHub returned an invalid response.', {
      cause,
    });
  }
}

/** Resolve a GitHub branch, tag, or `HEAD` ref to a full commit SHA (SHA-1 or SHA-256) via the public API. */
export async function resolveGithubRef(
  owner: string,
  repo: string,
  ref = 'HEAD',
): Promise<GithubCommit> {
  const parsed = parseRepository(owner, repo);
  if (!parsed) {
    throw new GithubFetchError(400, 'invalid_repository', 'Invalid GitHub repository URL.');
  }
  const lower = ref.toLowerCase();
  if (SHA_PATTERN.test(lower)) {
    return { ...parsed, sha: lower };
  }
  const url = `https://api.github.com/repos/${parsed.owner}/${parsed.repo}/commits/${encodeURIComponent(ref)}`;
  const target = `${parsed.owner}/${parsed.repo}@${ref}`;
  const body = await requestGithubApi(
    url,
    `resolving ${target}`,
    `Public repository ${target} was not found.`,
  );
  const parsedBody = GithubCommitResponse.safeParse(body);
  if (!parsedBody.success) {
    throw new GithubFetchError(502, 'github_error', 'GitHub returned an invalid commit SHA.');
  }
  return { ...parsed, sha: parsedBody.data.sha };
}

function isSpecInputPath(path: string): boolean {
  if (!path.startsWith('.ael/')) {
    return false;
  }
  const rel = path.slice('.ael/'.length);
  if (rel === '' || rel.includes('..')) {
    return false;
  }
  const segments = rel.split('/');
  if (segments.some((seg) => seg === '' || seg.startsWith('.'))) {
    return false;
  }
  // The pins locate each bound symbol: the browser has no source index to resolve them.
  if (rel === 'kcl.mod' || rel === 'kcl.mod.lock' || rel === 'ael.pins') {
    return true;
  }
  if (rel.endsWith('.k')) {
    return true;
  }
  // Local KCL packages under `.ael/` may also carry nested `kcl.mod` files.
  const leaf = segments[segments.length - 1];
  return leaf === 'kcl.mod' || leaf === 'kcl.mod.lock';
}

function specTooLargeError(): GithubFetchError {
  return new GithubFetchError(
    413,
    'spec_too_large',
    'Specification files exceed the 5 MiB browser compilation limit.',
  );
}

function checkTotalBytes(totalBytes: number): void {
  if (totalBytes > MAX_TOTAL_BYTES) {
    throw specTooLargeError();
  }
}

/**
 * Read a response body incrementally while enforcing `MAX_TOTAL_BYTES` across all files.
 * Cancels the stream immediately if the cap is exceeded; falls back to `arrayBuffer()` only
 * when `res.body` is null (e.g. a synthetic Response mock).
 */
async function readBytesCapped(
  res: Response,
  addBytes: (byteCount: number) => void,
  remainingBytes: () => number,
  signal: AbortSignal,
): Promise<Uint8Array> {
  const lengthHeader = res.headers.get('content-length');
  if (lengthHeader !== null && /^\d+$/.test(lengthHeader.trim())) {
    if (Number(lengthHeader) > remainingBytes()) {
      await res.body?.cancel().catch(() => {});
      throw specTooLargeError();
    }
  }
  if (res.body === null) {
    const bytes = new Uint8Array(await res.arrayBuffer().catch(unreachable));
    addBytes(bytes.byteLength);
    return bytes;
  }
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let length = 0;
  try {
    for (;;) {
      if (signal.aborted) {
        throw signal.reason ?? new DOMException('Aborted', 'AbortError');
      }
      const { done, value } = await reader.read().catch(unreachable);
      if (done) {
        break;
      }
      addBytes(value.byteLength);
      chunks.push(value);
      length += value.byteLength;
    }
  } catch (error: unknown) {
    await reader.cancel().catch(() => {});
    throw error;
  }
  const out = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return out;
}

/**
 * Fetch every `.ael/` specification file for a pinned public GitHub commit.
 * Returns a map from repo-relative path (e.g. `.ael/kcl.mod`, `.ael/system.k`) to UTF-8 bytes.
 */
export async function fetchGithubSpecFiles(
  commit: GithubCommit,
): Promise<Record<string, Uint8Array>> {
  const treeUrl = `https://api.github.com/repos/${commit.owner}/${commit.repo}/git/trees/${commit.sha}?recursive=1`;
  const tree = await requestGithubApi(
    treeUrl,
    `listing ${commit.owner}/${commit.repo}`,
    `Public repository ${commit.owner}/${commit.repo} at ${commit.sha.slice(0, 7)} was not found.`,
  );
  const parsedTree = GithubTreeResponse.safeParse(tree);
  if (!parsedTree.success) {
    throw new GithubFetchError(502, 'github_error', 'GitHub returned an invalid tree response.');
  }
  const data = parsedTree.data;
  // GitHub caps a recursive listing and says so: the missing entries would silently drop spec
  // files, so the bundle would compile from a partial `.ael/` tree.
  if (data.truncated === true) {
    throw new GithubFetchError(
      502,
      'github_truncated',
      `GitHub truncated the file listing for ${commit.owner}/${commit.repo}@${commit.sha.slice(0, 7)}; its specification is too large to fetch as a complete tree.`,
    );
  }
  const entries = data.tree.filter(
    (entry): entry is Required<Pick<TreeEntry, 'path'>> & TreeEntry =>
      entry.type === 'blob' &&
      entry.mode !== '120000' &&
      typeof entry.path === 'string' &&
      isSpecInputPath(entry.path),
  );

  if (!entries.some((entry) => entry.path === '.ael/kcl.mod')) {
    throw new GithubFetchError(
      404,
      'missing_spec',
      `${commit.owner}/${commit.repo}@${commit.sha.slice(0, 7)} does not contain an .ael/kcl.mod specification.`,
    );
  }
  if (entries.length > MAX_SPEC_FILES) {
    throw new GithubFetchError(
      413,
      'spec_too_large',
      `Specification exceeds ${MAX_SPEC_FILES} files.`,
    );
  }

  // A listing may omit sizes, so downloaded bytes are counted incrementally as well.
  checkTotalBytes(entries.reduce((total, entry) => total + (entry.size ?? 0), 0));

  let totalBytes = 0;
  const addBytes = (byteCount: number) => {
    totalBytes += byteCount;
    checkTotalBytes(totalBytes);
  };
  const files: Record<string, Uint8Array> = {};
  const controller = new AbortController();
  await pMap(
    entries,
    async (entry) => {
      const encodedPath = entry.path.split('/').map(encodeURIComponent).join('/');
      const rawUrl = `https://raw.githubusercontent.com/${commit.owner}/${commit.repo}/${commit.sha}/${encodedPath}`;
      try {
        const res = await fetchGithub(rawUrl, {
          signal: controller.signal,
          notFound: `File ${entry.path} was not found in ${commit.owner}/${commit.repo}@${commit.sha.slice(0, 7)}.`,
          onError: (status) => `Failed to fetch ${entry.path} from GitHub (${status}).`,
        });
        files[entry.path] = await readBytesCapped(
          res,
          addBytes,
          () => MAX_TOTAL_BYTES - totalBytes,
          controller.signal,
        );
      } catch (error: unknown) {
        controller.abort(error);
        throw error;
      }
    },
    { concurrency: DOWNLOAD_CONCURRENCY, signal: controller.signal },
  );

  return files;
}
