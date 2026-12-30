// TanStack Query options for every `/api` endpoint: read through the workspace's backend, return
// typed data. Query keys start with `['ael', ws]` so a workspace can be invalidated at once.
import { queryOptions, useQuery, useSuspenseQuery } from '@tanstack/react-query';
import { z } from 'zod';
import { cached } from './cache';
import type { SnapshotChunks } from './chunks';
import { pagesSnapshot, wasmBundleChunks } from './chunks';
import { ApiError, NetworkError } from './errors';
import { isGithubWorkspace } from './github';
import type { Graph } from './graph';
import { buildGraph } from './graph';
import { jsonlChunks } from './jsonl';
import type { ContextScope } from './schema';
import { WorkspacesReport } from './schema';
import type { QueryKind, QueryResult, WorkbenchQuery } from './transport';
import { readLiveQuery, resolveFromChunks } from './transport';
import { loadGithubWasmBundle } from './wasm';

export { ApiError, NetworkError, NO_SNAPSHOT_SOURCE } from './errors';
export { workspaceApiBase } from './transport';

const ErrorBody = z.strictObject({
  error: z.strictObject({ code: z.string(), message: z.string() }),
});

const demoFlag = import.meta.env.VITE_STATIC_DEMO;

/** The data file `ael export` names in the page it writes; absent under `ael serve` and on Pages. */
export const snapshotFile =
  typeof document === 'undefined'
    ? undefined
    : document.querySelector<HTMLMetaElement>('meta[name="ael-snapshot"]')?.content;

/** Whether this page reads a snapshot, a Pages build's or an exported site's, not `ael serve`. */
export const staticDemo = demoFlag === '1' || demoFlag === 'true' || snapshotFile !== undefined;

/** A non-2xx answer as an `ApiError`: the server's own code when its body is one, else HTTP's. */
async function httpError(res: Response): Promise<ApiError> {
  const text = await res.text().catch(() => '');
  try {
    const body = ErrorBody.safeParse(JSON.parse(text));
    if (body.success) {
      return new ApiError(res.status, body.data.error.code, body.data.error.message);
    }
  } catch {
    // A proxy, CDN or static host answered with HTML or plain text.
  }
  return new ApiError(res.status, 'http_error', res.statusText || `HTTP ${res.status}`);
}

const request = (path: string, accept: string): Promise<Response> =>
  fetch(path, { headers: { accept } }).catch((cause: unknown) => {
    throw new NetworkError(path, cause);
  });

const bodyText = (res: Response, path: string): Promise<string> =>
  res.text().catch((cause: unknown) => {
    throw new NetworkError(path, cause);
  });

/**
 * GET `path` as JSON. A Pages 404 is a missing chunk (`undefined`), read before any body. A 2xx
 * that is not JSON, such as a static host's `index.html` fallback, is an `invalid_response`.
 */
async function getJson(path: string, backend: 'live' | 'pages' = 'live'): Promise<unknown> {
  const res = await request(path, 'application/json');
  if (backend === 'pages' && res.status === 404) {
    return undefined;
  }
  if (!res.ok) {
    throw await httpError(res);
  }
  const text = await bodyText(res, path);
  try {
    const json: unknown = JSON.parse(text);
    return json;
  } catch (cause: unknown) {
    throw new ApiError(502, 'invalid_response', `${path} did not answer with JSON.`, { cause });
  }
}

export const snapshotRoot = `${import.meta.env.BASE_URL}demo-data/`;

/** The exported site's one data file, fetched whole on the first read. */
const exportedChunks = cached(async (path: string) => {
  const res = await request(path, 'application/jsonl');
  if (!res.ok) {
    throw await httpError(res);
  }
  return jsonlChunks(await bodyText(res, path));
});

const pages = pagesSnapshot(async (path) =>
  snapshotFile === undefined
    ? getJson(`${snapshotRoot}${path}.json`, 'pages')
    : (await exportedChunks(snapshotFile))(path),
);

/**
 * The snapshot `ws` is read from: a GitHub workspace compiled in the browser, or an export.
 * Each backend caches its own workspaces.
 */
async function workspaceChunks(ws: string): Promise<SnapshotChunks> {
  return isGithubWorkspace(ws)
    ? wasmBundleChunks(await loadGithubWasmBundle(ws))
    : pages.workspace(ws);
}

/** Answer `query` for `ws` from whichever backend this build targets. */
async function readQuery<K extends QueryKind>(
  ws: string,
  query: WorkbenchQuery<K>,
): Promise<QueryResult<K>> {
  return staticDemo
    ? resolveFromChunks(await workspaceChunks(ws), query)
    : readLiveQuery(getJson, ws, query);
}

export const workspacesQuery = () =>
  queryOptions({
    queryKey: ['ael', 'workspaces'],
    queryFn: async () =>
      staticDemo
        ? pages.readWorkspaces()
        : WorkspacesReport.parse(await getJson('/api/workspaces')),
  });

/**
 * The workspace switcher's choices: the workspace list the API reports, plus the route's own
 * workspace when the list does not carry it.
 *
 * A pinned GitHub repository compiles in the browser from its fetched `.ael/` tree, so it is never
 * part of the served list; it has to come from the route (`/w/$ws`), which is also the only place
 * that knows it when the Workbench is served under a base path such as `/ael/` on GitHub Pages.
 */
export function workspaceChoices(listed: readonly string[], active: string): string[] {
  return isGithubWorkspace(active) && !listed.includes(active) ? [...listed, active] : [...listed];
}

export const graphQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'graph'],
    queryFn: () => readQuery(ws, { kind: 'graph' }),
  });

export const mapQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'map'],
    queryFn: () => readQuery(ws, { kind: 'map' }),
  });

/** Subscribe to the workspace map report (eagerly fetched by the shell). */
export const useMapReport = (ws: string) => useQuery(mapQuery(ws)).data;

/** How a check runs: `ael check [--strict] [--base <rev>]`. */
interface CheckRun {
  strict?: boolean;
  base?: string;
}

export const checkQuery = (ws: string, run: CheckRun = {}) =>
  queryOptions({
    queryKey: ['ael', ws, 'check', run.strict ?? false, run.base ?? ''],
    queryFn: () => readQuery(ws, { kind: 'check', strict: run.strict, base: run.base }),
  });

/** Subscribe to the default check query state. The shell schedules its background fetch. */
export const useCheckQuery = (ws: string) => useQuery({ ...checkQuery(ws), enabled: false });

/** Subscribe to the default report. The shell schedules its background fetch. */
export const useCheckReport = (ws: string) => useCheckQuery(ws).data;

export const historyQuery = (ws: string, key: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'history', key],
    queryFn: () => readQuery(ws, { kind: 'history', key }),
  });

/** Context envelope with snippets, full. */
export const contextQuery = (ws: string, key: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'context', key],
    queryFn: () => readQuery(ws, { kind: 'context', key }),
  });

/** Spotlight membership is independent of source snippets. */
export const carriedQuery = (ws: string, key: string, scope: ContextScope) =>
  queryOptions({
    queryKey: ['ael', ws, 'carried', key, scope],
    queryFn: () => readQuery(ws, { kind: 'carried', key, scope }),
  });

export const renderedContextQuery = (
  ws: string,
  key: string,
  scope: ContextScope,
  snippets: boolean,
) =>
  queryOptions({
    queryKey: ['ael', ws, 'rendered-context', key, scope, snippets],
    queryFn: () => readQuery(ws, { kind: 'renderedContext', key, scope, snippets }),
  });

/**
 * The resolved and unresolved anchors of `keys` (full, no snippets), fetched in chunks and
 * merged. What the `pinned` mark reads.
 */
export const anchorsQuery = (ws: string, keys: readonly string[]) =>
  queryOptions({
    queryKey: ['ael', ws, 'anchors', keys],
    queryFn: () => readQuery(ws, { kind: 'anchors', keys }),
  });

/** Branches, tags and recent commits for the revision picker. */
export const revisionsQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'revisions'],
    queryFn: () => readQuery(ws, { kind: 'revisions' }),
  });

/** The diff and the Markdown `ael diff <a> <b> --fail-on=breaking` prints. */
export const renderedDiffQuery = (ws: string, a?: string, b?: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'rendered-diff', a ?? 'HEAD', b ?? 'worktree'],
    queryFn: () => readQuery(ws, { kind: 'renderedDiff', a, b }),
  });

/** `a` defaults to HEAD, `b` to the worktree. */
export const diffQuery = (ws: string, a?: string, b?: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'diff', a ?? 'HEAD', b ?? 'worktree'],
    queryFn: () => readQuery(ws, { kind: 'diff', a, b }),
  });

export const contractQuery = (ws: string, file: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'contract', file],
    queryFn: () => readQuery(ws, { kind: 'contract', file }),
  });

export const scanQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'scan'],
    queryFn: () => readQuery(ws, { kind: 'scan' }),
  });

/** 1-based inclusive lines; the server returns at most `SOURCE_CHUNK` lines. */
export const sourceQuery = (ws: string, file: string, start: number, end: number) =>
  queryOptions({
    queryKey: ['ael', ws, 'source', file, start, end],
    queryFn: () => readQuery(ws, { kind: 'sourceSlice', file, start, end }),
  });

/**
 * Every line of `file`. Live reads use capped slices for files up to 2 MiB. Snapshots return
 * the exported lines in one request or `NO_SNAPSHOT_SOURCE` when absent.
 */
export const fullSourceQuery = (ws: string, file: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'source-full', file],
    queryFn: () => readQuery(ws, { kind: 'fullSource', file }),
  });

/** A snapshot's files: every one of them opens (its contract, and its source when exported). */
export const snapshotFilesQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'snapshot-files'],
    queryFn: () => readQuery(ws, { kind: 'snapshotFiles' }),
    enabled: staticDemo,
  });

/** Branch, HEAD and whether the workspace has uncommitted changes. */
export const gitQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'git'],
    queryFn: () => readQuery(ws, { kind: 'git' }),
  });

/** The workspace graph, suspending until loaded. */
export const useGraph = (ws: string): Graph =>
  useSuspenseQuery({ ...graphQuery(ws), select: buildGraph }).data;
