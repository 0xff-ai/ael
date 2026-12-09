// TanStack Query options for every `/api` endpoint: fetch, parse with the strict schema, return
// typed data. Query keys start with `['ael', ws]` so a workspace can be invalidated at once.
import { queryOptions, useQuery, useSuspenseQuery } from '@tanstack/react-query';
import { z } from 'zod';
import { isGithubWorkspace } from './github';
import { buildGraph, type Graph } from './graph';
import { keyOf } from './keys';
import {
  CheckReport,
  ContextEnvelope,
  DiffReport,
  EditContractBatch,
  GitRevisions,
  GitState,
  GraphReport,
  HistoryReport,
  MapReport,
  RenderedContext,
  RenderedDiff,
  RepoScan,
  ResolvedAnchor,
  SourceSlice,
  WorkspacesReport,
} from './schema';
import { loadGithubWasmBundle, resolveBundleEndpoint, WasmCompileError } from './wasm';

const ErrorBody = z.strictObject({
  error: z.strictObject({ code: z.string(), message: z.string() }),
});

/** A non-2xx answer from the server; `code` is the server's (or engine's) category. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

/** The request never got an answer (server down, connection dropped). */
export class NetworkError extends Error {
  constructor(path: string, cause: unknown) {
    super(`no answer from ${path}`, { cause });
  }
}

const demoFlag = import.meta.env.VITE_STATIC_DEMO;
export const staticDemo = demoFlag === '1' || demoFlag === 'true';

async function getJson(path: string): Promise<unknown> {
  const res = await fetch(path, { headers: { accept: 'application/json' } }).catch(
    (cause: unknown) => {
      throw new NetworkError(path, cause);
    },
  );
  const json: unknown = await res.json();
  if (!res.ok) {
    const body = ErrorBody.safeParse(json);
    throw body.success
      ? new ApiError(res.status, body.data.error.code, body.data.error.message)
      : new ApiError(res.status, 'http_error', res.statusText);
  }
  return json;
}

const snapshotRoot = `${import.meta.env.BASE_URL}demo-data/`;
const unavailable = () =>
  new ApiError(400, 'snapshot_unavailable', 'Unavailable in this snapshot.');
const snapshotCache = new Map<string, Promise<unknown>>();

function snapshot(path: string): Promise<unknown> {
  const cached = snapshotCache.get(path);
  if (cached !== undefined) return cached;
  const pending = getJson(`${snapshotRoot}${path}.json`).catch((error: unknown) => {
    snapshotCache.delete(path);
    throw error;
  });
  snapshotCache.set(path, pending);
  return pending;
}

const SnapshotIndex = z.object({
  entities: z.record(z.string(), z.number().int().nonnegative()),
  files: z.record(
    z.string(),
    z.object({ index: z.number().int().nonnegative(), hasSource: z.boolean() }),
  ),
});
const EntitySnapshot = z.object({
  context: RenderedContext,
  mandatory: z.array(z.string()),
  history: HistoryReport,
});
const FileSnapshot = z.object({ contract: EditContractBatch });

async function snapshotIndex(ws: string) {
  return SnapshotIndex.parse(await snapshot(`w/${ws}/index`));
}

async function entitySnapshot(ws: string, key: string) {
  const index = (await snapshotIndex(ws)).entities;
  if (!Object.hasOwn(index, key)) throw unavailable();
  return EntitySnapshot.parse(await snapshot(`w/${ws}/entity/${index[key]}`));
}

async function githubWasmBundle(ws: string) {
  try {
    return await loadGithubWasmBundle(ws);
  } catch (error: unknown) {
    if (error instanceof WasmCompileError) {
      throw new ApiError(error.status, error.code, error.message);
    }
    throw error;
  }
}

function activeGithubWorkspace(): string | undefined {
  const path = globalThis.location?.pathname;
  if (!path) return undefined;
  const match = /^\/w\/([^/]+)/.exec(path);
  const ws = match?.[1];
  return ws !== undefined && isGithubWorkspace(ws) ? ws : undefined;
}

async function staticResponse(path: string): Promise<unknown> {
  if (path === '/api/workspaces') {
    const report = WorkspacesReport.parse(await snapshot('workspaces'));
    const active = activeGithubWorkspace();
    if (active !== undefined && !report.workspaces.includes(active)) {
      return { workspaces: [...report.workspaces, active] };
    }
    return report;
  }
  const url = new URL(path, 'https://snapshot.invalid');
  const match = /^\/api\/(w\/[a-z0-9][a-z0-9_-]*)\/([^/]+)(?:\/([^/]+))?$/.exec(url.pathname);
  if (!match?.[1]) throw unavailable();
  const [, workspace, endpoint, encodedKey] = match;
  const ws = workspace.slice(2);
  if (isGithubWorkspace(ws)) {
    const bundle = await githubWasmBundle(ws);
    try {
      return resolveBundleEndpoint(bundle, endpoint ?? '', encodedKey, url.searchParams);
    } catch (error: unknown) {
      if (error instanceof WasmCompileError) {
        throw new ApiError(error.status, error.code, error.message);
      }
      throw error;
    }
  }
  const { workspaces } = WorkspacesReport.parse(await snapshot('workspaces'));
  if (!workspaces.includes(ws)) throw unavailable();
  const params = url.searchParams;
  switch (endpoint) {
    case 'graph':
    case 'map':
    case 'check':
    case 'scan':
    case 'revisions':
    case 'git':
      return snapshot(`${workspace}/${endpoint}`);
    case 'context':
    case 'history': {
      if (encodedKey === undefined) throw unavailable();
      const { context, history } = await entitySnapshot(ws, decodeURIComponent(encodedKey));
      if (endpoint === 'history') return history;
      return params.get('format') === 'markdown' ? context : context.envelope;
    }
    case 'source':
    case 'contract':
      break;
    default:
      throw unavailable();
  }
  const file = params.get('file');
  const files = SnapshotIndex.parse(await snapshot(`${workspace}/index`)).files;
  const entry = file === null || !Object.hasOwn(files, file) ? undefined : files[file];
  if (file === null || entry === undefined) throw unavailable();
  if (endpoint === 'source') {
    if (!entry.hasSource) throw unavailable();
    const start = Number(params.get('start'));
    const requestedEnd = Number(params.get('end'));
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(requestedEnd) ||
      start < 1 ||
      requestedEnd < start
    )
      throw unavailable();
    const lines = z.array(z.string()).parse(await snapshot(`${workspace}/source/${entry.index}`));
    const end = Math.min(requestedEnd, start + 399, lines.length);
    return { file, start, end, total: lines.length, lines: lines.slice(start - 1, end) };
  }
  return FileSnapshot.parse(await snapshot(`${workspace}/file/${entry.index}`)).contract;
}

async function get<T>(path: string, schema: z.ZodType<T>): Promise<T> {
  return schema.parse(await (staticDemo ? staticResponse(path) : getJson(path)));
}

const w = (ws: string) => `/api/w/${encodeURIComponent(ws)}`;

const query = (params: Record<string, string | number | undefined>): string => {
  const defined = Object.entries(params).flatMap(([k, v]) =>
    v === undefined ? [] : [[k, String(v)]],
  );
  return defined.length === 0 ? '' : `?${new URLSearchParams(defined)}`;
};

export const workspacesQuery = () =>
  queryOptions({
    queryKey: ['ael', 'workspaces'],
    queryFn: () => get('/api/workspaces', WorkspacesReport),
  });

export const graphQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'graph'],
    queryFn: () => get(`${w(ws)}/graph`, GraphReport),
  });

export const mapQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'map'],
    queryFn: () => get(`${w(ws)}/map`, MapReport),
  });

/** How a check runs: `ael check [--strict] [--base <rev>]`. */
interface CheckRun {
  strict?: boolean;
  base?: string;
}

export const checkQuery = (ws: string, run: CheckRun = {}) =>
  queryOptions({
    queryKey: ['ael', ws, 'check', run.strict ?? false, run.base ?? ''],
    queryFn: () =>
      get(
        `${w(ws)}/check${query({
          strict: run.strict === true ? 'true' : undefined,
          base: run.base,
        })}`,
        CheckReport,
      ),
  });

/** Subscribe to the default report. The shell schedules its background fetch. */
export const useCheckReport = (ws: string) => useQuery({ ...checkQuery(ws), enabled: false }).data;

export const historyQuery = (ws: string, key: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'history', key],
    queryFn: () => get(`${w(ws)}/history/${encodeURIComponent(key)}`, HistoryReport),
  });

/** Context envelope with snippets, unlimited. */
export const contextQuery = (ws: string, key: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'context', key],
    queryFn: () => get(`${w(ws)}/context/${encodeURIComponent(key)}`, ContextEnvelope),
  });

/**
 * What the context of `key` carries at `maxTokens` (0: unlimited): the entity keys, the
 * estimated tokens and whether the budget shed anything. What the graph's Agent Spotlight reads.
 */
export const carriedQuery = (ws: string, key: string, maxTokens: number, snippets: boolean) =>
  queryOptions({
    queryKey: ['ael', ws, 'carried', key, maxTokens, snippets],
    queryFn: async () => {
      if (staticDemo && maxTokens === 1) {
        if (isGithubWorkspace(ws)) {
          const bundle = await githubWasmBundle(ws);
          const idx = bundle.index.entities[key];
          const entry = idx === undefined ? undefined : bundle.entities[idx];
          if (!entry) throw unavailable();
          return { keys: entry.mandatory, tokens: 0, truncated: true };
        }
        const { mandatory } = await entitySnapshot(ws, key);
        return { keys: mandatory, tokens: 0, truncated: true };
      }
      const params = query({ max_tokens: maxTokens, snippets: snippets ? 'true' : 'false' });
      const envelope = await get(
        `${w(ws)}/context/${encodeURIComponent(key)}${params}`,
        ContextEnvelope,
      );
      return {
        keys: envelope.entities.map((e) => keyOf(e.key)),
        tokens: envelope.estimated_tokens,
        truncated: envelope.truncated,
      };
    },
  });

/**
 * The context an agent running `ael inspect <key>` gets now: the envelope clamped to `maxTokens`
 * (0: unlimited) and the Markdown it prints. `snippets` is `--snippets`.
 */
export const renderedContextQuery = (
  ws: string,
  key: string,
  maxTokens: number,
  snippets: boolean,
) =>
  queryOptions({
    queryKey: ['ael', ws, 'rendered-context', key, maxTokens, snippets],
    queryFn: () => {
      const params = query({
        max_tokens: maxTokens,
        snippets: snippets ? 'true' : 'false',
        format: 'markdown',
      });
      return get(`${w(ws)}/context/${encodeURIComponent(key)}${params}`, RenderedContext);
    },
  });

/** Keys per request when resolving many entities' anchors at once (keeps the URL short). */
const ANCHOR_CHUNK = 50;

/**
 * The resolved and unresolved anchors of `keys` (unlimited, no snippets), fetched in chunks and
 * merged. What the `locked` mark reads.
 */
export const anchorsQuery = (ws: string, keys: readonly string[]) =>
  queryOptions({
    queryKey: ['ael', ws, 'anchors', keys],
    queryFn: async () => {
      if (staticDemo) {
        if (isGithubWorkspace(ws)) {
          await githubWasmBundle(ws);
          return { resolved: [], unresolved: [] };
        }
        const anchors = z.array(ResolvedAnchor).parse(await snapshot(`w/${ws}/anchors`));
        const selected = new Set(keys);
        return {
          resolved: anchors.filter((anchor) => selected.has(keyOf(anchor.entity))),
          unresolved: [],
        };
      }
      const chunks: string[][] = [];
      for (let i = 0; i < keys.length; i += ANCHOR_CHUNK) {
        chunks.push(keys.slice(i, i + ANCHOR_CHUNK));
      }
      const envelopes = await Promise.all(
        chunks.map((chunk) =>
          get(
            `${w(ws)}/context?max_tokens=0&snippets=false&${chunk.map((k) => `key=${encodeURIComponent(k)}`).join('&')}`,
            ContextEnvelope,
          ),
        ),
      );
      return {
        resolved: envelopes.flatMap((e) => e.resolved_anchors),
        unresolved: envelopes.flatMap((e) => e.unresolved_anchors),
      };
    },
  });

/** Branches, tags and recent commits for the revision picker. */
export const revisionsQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'revisions'],
    queryFn: () => get(`${w(ws)}/revisions`, GitRevisions),
  });

/** The diff and the Markdown `ael diff <a> <b> --fail-on-breaking` prints. */
export const renderedDiffQuery = (ws: string, a?: string, b?: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'rendered-diff', a ?? 'HEAD', b ?? 'worktree'],
    queryFn: () => get(`${w(ws)}/diff${query({ a, b, format: 'markdown' })}`, RenderedDiff),
  });

/** `a` defaults to HEAD, `b` to the worktree. */
export const diffQuery = (ws: string, a?: string, b?: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'diff', a ?? 'HEAD', b ?? 'worktree'],
    queryFn: () => get(`${w(ws)}/diff${query({ a, b })}`, DiffReport),
  });

export const contractQuery = (ws: string, file: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'contract', file],
    queryFn: () => get(`${w(ws)}/contract${query({ file })}`, EditContractBatch),
  });

export const scanQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'scan'],
    queryFn: () => get(`${w(ws)}/scan`, RepoScan),
  });

/** 1-based inclusive lines; the server returns at most 400. */
export const sourceQuery = (ws: string, file: string, start: number, end: number) =>
  queryOptions({
    queryKey: ['ael', ws, 'source', file, start, end],
    queryFn: () => get(`${w(ws)}/source${query({ file, start, end })}`, SourceSlice),
  });

/** Lines per `/source` request: the server's own cap. */
export const SOURCE_CHUNK = 400;

/** A whole file's lines. */
interface FullSource {
  file: string;
  lines: string[];
}

/**
 * The 1-based inclusive ranges still to fetch once lines `1..after` are in, `size` lines each,
 * up to `total`.
 */
export function sourceChunks(
  after: number,
  total: number,
  size = SOURCE_CHUNK,
): [number, number][] {
  const step = Math.max(1, size);
  const out: [number, number][] = [];
  for (let start = after + 1; start <= total; start += step) {
    out.push([start, Math.min(total, start + step - 1)]);
  }
  return out;
}

/**
 * Every line of a file through a slice fetcher: the first slice learns the total and how many
 * lines the server hands out at once, the rest are fetched in parallel. Each slice's own `end`
 * is trusted, so a server that answers short gets asked again for what is missing.
 */
export async function loadFullSource(
  fetchSlice: (start: number, end: number) => Promise<SourceSlice>,
): Promise<FullSource> {
  const first = await fetchSlice(1, SOURCE_CHUNK);
  const slices: SourceSlice[] = [first];
  const size = first.lines.length > 0 ? first.lines.length : SOURCE_CHUNK;
  let pending = sourceChunks(first.end, first.total, size);
  while (pending.length > 0) {
    const asked = pending;
    const got = await Promise.all(asked.map(([start, end]) => fetchSlice(start, end)));
    slices.push(...got);
    pending = got.flatMap((slice, i) => {
      const end = asked[i]?.[1] ?? slice.end;
      // No progress means no more lines to have: stop rather than ask forever.
      return slice.lines.length > 0 && slice.end < end ? sourceChunks(slice.end, end, size) : [];
    });
  }
  slices.sort((a, b) => a.start - b.start);
  return { file: first.file, lines: slices.flatMap((s) => s.lines) };
}

/** The error a file without exported source answers with in a snapshot. */
export const NO_SNAPSHOT_SOURCE = 'source_not_in_snapshot';

/**
 * Every line of `file`. Live, in 400-line slices (the server refuses files over 2 MiB); in a
 * snapshot, the exported line array in one request, or `NO_SNAPSHOT_SOURCE` when it has none.
 */
export const fullSourceQuery = (ws: string, file: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'source-full', file],
    queryFn: async (): Promise<FullSource> => {
      if (staticDemo) {
        if (isGithubWorkspace(ws)) {
          const bundle = await githubWasmBundle(ws);
          const entry = bundle.index.files[file];
          if (entry === undefined || !entry.hasSource) {
            throw new ApiError(404, NO_SNAPSHOT_SOURCE, 'Source not in this snapshot.');
          }
          const lines = bundle.sources[String(entry.index)];
          if (lines === undefined) {
            throw new ApiError(404, NO_SNAPSHOT_SOURCE, 'Source not in this snapshot.');
          }
          return { file, lines };
        }
        const files = (await snapshotIndex(ws)).files;
        const entry = Object.hasOwn(files, file) ? files[file] : undefined;
        if (entry === undefined || !entry.hasSource) {
          throw new ApiError(404, NO_SNAPSHOT_SOURCE, 'Source not in this snapshot.');
        }
        const lines = z.array(z.string()).parse(await snapshot(`w/${ws}/source/${entry.index}`));
        return { file, lines };
      }
      return loadFullSource((start, end) =>
        get(`${w(ws)}/source${query({ file, start, end })}`, SourceSlice),
      );
    },
  });

/** A snapshot's files: every one of them opens (its contract, and its source when exported). */
export const snapshotFilesQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'snapshot-files'],
    queryFn: async () =>
      isGithubWorkspace(ws)
        ? Object.keys((await githubWasmBundle(ws)).index.files)
        : Object.keys((await snapshotIndex(ws)).files),
    enabled: staticDemo,
  });

/** Branch, HEAD and whether the workspace has uncommitted changes. */
export const gitQuery = (ws: string) =>
  queryOptions({
    queryKey: ['ael', ws, 'git'],
    queryFn: () => get(`${w(ws)}/git`, GitState),
  });

/** The workspace graph, suspending until loaded. */
export const useGraph = (ws: string): Graph =>
  useSuspenseQuery({ ...graphQuery(ws), select: buildGraph }).data;
