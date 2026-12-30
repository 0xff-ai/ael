// Every read the Workbench makes of a workspace, as typed data rather than URLs, and the two ways
// to answer it: over HTTP from `ael serve`, or from a chunked snapshot (a Pages export or a
// browser-compiled GitHub workspace). Neither reader knows which backend the build targets.
import type { z } from 'zod';
import type { ReportKind, SnapshotChunks } from './chunks';
import { REPORT_SCHEMAS } from './chunks';
import { ApiError, NO_SNAPSHOT_SOURCE, snapshotUnavailable } from './errors';
import { keyOf } from './keys';
import type {
  CheckReport,
  ContextScope,
  GitRevisions,
  GitState,
  GraphReport,
  MapReport,
  RepoScan,
  ResolvedAnchor,
  UnresolvedAnchor,
} from './schema';
import {
  ContextEnvelope,
  DiffReport,
  EditContractBatch,
  HistoryReport,
  RenderedContext,
  RenderedDiff,
  SourceSlice,
} from './schema';
import type { EntitySnapshot } from './snapshot';
import { sliceSourceLines } from './snapshot';
import type { FullSource } from './source';
import { loadFullSource, normalizeSourcePath } from './source';
import type { WasmBundle } from './wasm';

/** The anchors of a set of entities, as the `pinned` mark reads them. */
interface Anchors {
  resolved: ResolvedAnchor[];
  unresolved: UnresolvedAnchor[];
}

type NoParams = Record<never, never>;

/** Each query: what it takes besides the workspace, and the validated answer it resolves to. */
interface Queries {
  graph: { params: NoParams; result: GraphReport };
  map: { params: NoParams; result: MapReport };
  /** `ael check [--strict] [--base <rev>]`; a snapshot holds only the default run. */
  check: { params: { strict?: boolean; base?: string }; result: CheckReport };
  scan: { params: NoParams; result: RepoScan };
  revisions: { params: NoParams; result: GitRevisions };
  git: { params: NoParams; result: GitState };
  history: { params: { key: string }; result: HistoryReport };
  /** A snapshot holds one envelope per entity, whatever the scope and snippets asked for. */
  context: {
    params: { key: string; scope?: ContextScope; snippets?: boolean };
    result: ContextEnvelope;
  };
  renderedContext: {
    params: { key: string; scope: ContextScope; snippets: boolean };
    result: RenderedContext;
  };
  /** The keys of the entities `key`'s context carries at `scope`. */
  carried: { params: { key: string; scope: ContextScope }; result: string[] };
  anchors: { params: { keys: readonly string[] }; result: Anchors };
  /** `a` defaults to HEAD, `b` to the worktree. Live only. */
  diff: { params: { a?: string; b?: string }; result: DiffReport };
  renderedDiff: { params: { a?: string; b?: string }; result: RenderedDiff };
  contract: { params: { file: string }; result: EditContractBatch };
  /** 1-based inclusive lines, at most `SOURCE_CHUNK` of them. */
  sourceSlice: { params: { file: string; start: number; end: number }; result: SourceSlice };
  fullSource: { params: { file: string }; result: FullSource };
  /** Every file a snapshot exports. Snapshot only. */
  snapshotFiles: { params: NoParams; result: string[] };
}

/** Every kind of query the Workbench makes. */
export type QueryKind = keyof Queries;

/** A query of one workspace, discriminated by `kind`. */
export type WorkbenchQuery<K extends QueryKind = QueryKind> = {
  [P in K]: { kind: P } & Queries[P]['params'];
}[K];

/** What a query of kind `K` resolves to. */
export type QueryResult<K extends QueryKind> = Queries[K]['result'];

/** One reader per query kind, each typed by its own query and answer. */
type Readers<Source> = {
  [K in QueryKind]: (source: Source, query: WorkbenchQuery<K>) => Promise<QueryResult<K>>;
};

/** How one backend answers any whole-workspace report: `query` asks for the report `kind`. */
type ReportReader<Source> = <K extends ReportKind>(
  source: Source,
  query: WorkbenchQuery<ReportKind>,
  kind: K,
) => Promise<WasmBundle[K]>;

/** The readers of every report kind, all answered by `read`. */
function reportReaders<Source>(read: ReportReader<Source>): Pick<Readers<Source>, ReportKind> {
  return {
    graph: (source, query) => read(source, query, 'graph'),
    map: (source, query) => read(source, query, 'map'),
    check: (source, query) => read(source, query, 'check'),
    scan: (source, query) => read(source, query, 'scan'),
    revisions: (source, query) => read(source, query, 'revisions'),
    git: (source, query) => read(source, query, 'git'),
  };
}

const own = <T>(record: Readonly<Record<string, T>>, key: string): T | undefined =>
  Object.hasOwn(record, key) ? record[key] : undefined;

async function entityOf(chunks: SnapshotChunks, key: string): Promise<EntitySnapshot> {
  const index = own((await chunks.readIndex()).entities, key);
  if (index === undefined) {
    throw snapshotUnavailable(chunks.unavailableMessage);
  }
  return chunks.readEntity(index);
}

/** A file's index entry, under the name the engine gives it (`./a.rs` is `a.rs`). */
async function fileOf(chunks: SnapshotChunks, file: string) {
  return own((await chunks.readIndex()).files, normalizeSourcePath(file));
}

/** `file`'s exported lines, or `undefined` when the snapshot has none. */
async function linesOf(chunks: SnapshotChunks, file: string) {
  const entry = await fileOf(chunks, file);
  return entry?.hasSource ? chunks.readSource(entry.index) : undefined;
}

const missingSource = () => new ApiError(404, NO_SNAPSHOT_SOURCE, 'Source not in this snapshot.');

const fromChunks: Readers<SnapshotChunks> = {
  ...reportReaders((chunks, _query, kind) => chunks.readReport(kind)),
  history: async (chunks, { key }) => (await entityOf(chunks, key)).history,
  context: async (chunks, { key }) => (await entityOf(chunks, key)).context.envelope,
  renderedContext: async (chunks, { key }) => (await entityOf(chunks, key)).context,
  carried: async (chunks, { key, scope }) => {
    const entity = await entityOf(chunks, key);
    return scope === 'essential'
      ? entity.essential
      : entity.context.envelope.entities.map((e) => keyOf(e.key));
  },
  anchors: async (chunks, { keys }) => {
    const selected = new Set(keys);
    const anchors = await chunks.readAnchors();
    return { resolved: anchors.filter((a) => selected.has(keyOf(a.entity))), unresolved: [] };
  },
  diff: async (chunks) => {
    throw snapshotUnavailable(chunks.unavailableMessage);
  },
  renderedDiff: async (chunks) => {
    throw snapshotUnavailable(chunks.unavailableMessage);
  },
  contract: async (chunks, { file }) => {
    const entry = await fileOf(chunks, file);
    if (entry === undefined) {
      throw snapshotUnavailable(chunks.unavailableMessage);
    }
    return (await chunks.readFile(entry.index)).contract;
  },
  sourceSlice: async (chunks, { file, start, end }) => {
    const lines = await linesOf(chunks, file);
    const slice =
      lines === undefined
        ? undefined
        : sliceSourceLines(normalizeSourcePath(file), lines, start, end);
    if (slice === undefined) {
      throw snapshotUnavailable(chunks.unavailableMessage);
    }
    return slice;
  },
  fullSource: async (chunks, { file }) => {
    const lines = await linesOf(chunks, file);
    if (lines === undefined) {
      throw missingSource();
    }
    return { file: normalizeSourcePath(file), lines };
  },
  snapshotFiles: async (chunks) => Object.keys((await chunks.readIndex()).files),
};

/** Answer `query` from a snapshot: the one resolver behind Pages exports and GitHub bundles. */
export function resolveFromChunks<K extends QueryKind>(
  chunks: SnapshotChunks,
  query: WorkbenchQuery<K>,
): Promise<QueryResult<K>> {
  return fromChunks[query.kind](chunks, query);
}

/** The `/api` prefix of a workspace's endpoints. */
export const workspaceApiBase = (ws: string): string => `/api/w/${encodeURIComponent(ws)}`;

/** The queries one `ael serve` request answers whole. */
export type LiveRequest = WorkbenchQuery<
  Exclude<QueryKind, 'carried' | 'fullSource' | 'snapshotFiles'>
>;

/** `path` with the defined `params` appended, in order, as a query string. */
function withParams(path: string, params: Record<string, string | number | undefined>): string {
  const defined = Object.entries(params).flatMap(([name, value]) =>
    value === undefined ? [] : [[name, String(value)]],
  );
  return defined.length === 0 ? path : `${path}?${new URLSearchParams(defined)}`;
}

/** The `ael serve` URL answering `request` for workspace `ws`. */
export function liveUrlForQuery(ws: string, request: LiveRequest): string {
  const base = workspaceApiBase(ws);
  switch (request.kind) {
    case 'graph':
    case 'map':
    case 'scan':
    case 'revisions':
    case 'git':
      return `${base}/${request.kind}`;
    case 'check':
      return withParams(`${base}/check`, {
        strict: request.strict === true ? 'true' : undefined,
        base: request.base,
      });
    case 'history':
      return `${base}/history/${encodeURIComponent(request.key)}`;
    case 'context':
      return withParams(`${base}/context/${encodeURIComponent(request.key)}`, {
        scope: request.scope,
        snippets: request.snippets === undefined ? undefined : String(request.snippets),
      });
    case 'renderedContext':
      return withParams(`${base}/context/${encodeURIComponent(request.key)}`, {
        scope: request.scope,
        snippets: String(request.snippets),
        format: 'markdown',
      });
    case 'anchors': {
      const keys = request.keys.map((key): [string, string] => ['key', key]);
      return `${base}/context?${new URLSearchParams([['snippets', 'false'], ...keys])}`;
    }
    case 'diff':
      return withParams(`${base}/diff`, { a: request.a, b: request.b });
    case 'renderedDiff':
      return withParams(`${base}/diff`, { a: request.a, b: request.b, format: 'markdown' });
    case 'contract':
      return withParams(`${base}/contract`, { file: request.file });
    case 'sourceSlice':
      return withParams(`${base}/source`, {
        file: request.file,
        start: request.start,
        end: request.end,
      });
  }
}

/** Keys per request when resolving many entities' anchors at once (keeps the URL short). */
const ANCHOR_CHUNK = 50;

/** One validated `ael serve` request. */
type LiveRead = <T>(request: LiveRequest, schema: z.ZodType<T>) => Promise<T>;

/**
 * The anchors of the `asked` entities among `anchors`, each once, in first-seen order. A context
 * request answers for its keys' whole neighbourhood, and batches share neighbours.
 */
function anchorsOf<A extends { entity: ResolvedAnchor['entity'] }>(
  asked: ReadonlySet<string>,
  anchors: Iterable<A>,
): A[] {
  const unique = new Map<string, A>();
  for (const anchor of anchors) {
    const id = JSON.stringify(anchor);
    if (asked.has(keyOf(anchor.entity)) && !unique.has(id)) {
      unique.set(id, anchor);
    }
  }
  return [...unique.values()];
}

const fromLive: Readers<LiveRead> = {
  ...reportReaders((read, query, kind) => read(query, REPORT_SCHEMAS[kind])),
  history: (read, query) => read(query, HistoryReport),
  context: (read, query) => read(query, ContextEnvelope),
  renderedContext: (read, query) => read(query, RenderedContext),
  carried: async (read, { key, scope }) => {
    const envelope = await read({ kind: 'context', key, scope, snippets: false }, ContextEnvelope);
    return envelope.entities.map((e) => keyOf(e.key));
  },
  anchors: async (read, { keys }) => {
    const batches: (readonly string[])[] = [];
    for (let i = 0; i < keys.length; i += ANCHOR_CHUNK) {
      batches.push(keys.slice(i, i + ANCHOR_CHUNK));
    }
    const envelopes = await Promise.all(
      batches.map((batch) => read({ kind: 'anchors', keys: batch }, ContextEnvelope)),
    );
    const asked = new Set(keys);
    return {
      resolved: anchorsOf(
        asked,
        envelopes.flatMap((e) => e.resolved_anchors),
      ),
      unresolved: anchorsOf(
        asked,
        envelopes.flatMap((e) => e.unresolved_anchors),
      ),
    };
  },
  diff: (read, query) => read(query, DiffReport),
  renderedDiff: (read, query) => read(query, RenderedDiff),
  contract: (read, query) => read(query, EditContractBatch),
  sourceSlice: (read, query) => read(query, SourceSlice),
  fullSource: (read, { file }) => {
    const path = normalizeSourcePath(file);
    return loadFullSource(
      (start, end) => read({ kind: 'sourceSlice', file: path, start, end }, SourceSlice),
      path,
    );
  },
  snapshotFiles: async () => {
    throw new ApiError(400, 'live_unavailable', 'Only a snapshot lists its files.');
  },
};

/**
 * Answer `query` from `ael serve` for workspace `ws`, fetching each URL through `getJson` and
 * validating every response with the query's schema.
 */
export function readLiveQuery<K extends QueryKind>(
  getJson: (url: string) => Promise<unknown>,
  ws: string,
  query: WorkbenchQuery<K>,
): Promise<QueryResult<K>> {
  const read: LiveRead = async (request, schema) =>
    schema.parse(await getJson(liveUrlForQuery(ws, request)));
  return fromLive[query.kind](read, query);
}
