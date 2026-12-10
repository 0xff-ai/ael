// Lazy browser-side WASM compiler client and in-memory Workbench snapshot adapter.
// Only spawns the Web Worker and downloads `ael-wasm.wasm` when a GitHub workspace is opened.
import { z } from 'zod';
import { fetchGithubSpecFiles, GithubFetchError, parseGithubWorkspace } from './github';
import {
  CheckReport,
  EditContractBatch,
  GitRevisions,
  GitState,
  GraphReport,
  HistoryReport,
  MapReport,
  RenderedContext,
  RepoScan,
  ResolvedAnchor,
} from './schema';
import type { CompileMeta } from './wasiRunner';
import type { WasmWorkerRequest, WasmWorkerResponse } from './wasm.worker';

const WasmEntitySnapshot = z.object({
  context: RenderedContext,
  mandatory: z.array(z.string()),
  history: HistoryReport,
});

const WasmFileSnapshot = z.object({
  contract: EditContractBatch,
});

export const WasmBundle = z.object({
  graph: GraphReport,
  map: MapReport,
  check: CheckReport,
  scan: RepoScan,
  revisions: GitRevisions,
  git: GitState,
  anchors: z.array(ResolvedAnchor),
  index: z.object({
    entities: z.record(z.string(), z.number().int().nonnegative()),
    files: z.record(
      z.string(),
      z.object({ index: z.number().int().nonnegative(), hasSource: z.boolean() }),
    ),
  }),
  entities: z.array(WasmEntitySnapshot),
  files: z.array(WasmFileSnapshot),
  sources: z.record(z.string(), z.array(z.string())),
});

export type WasmBundle = z.infer<typeof WasmBundle>;

export class WasmCompileError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

let workerInstance: Worker | undefined;
let nextRequestId = 1;
const inflight = new Map<
  number,
  { resolve: (bundle: unknown) => void; reject: (error: Error) => void }
>();

function getWorker(): Worker {
  if (workerInstance !== undefined) return workerInstance;
  const worker = new Worker(new URL('./wasm.worker.ts', import.meta.url), {
    type: 'module',
  });
  worker.addEventListener('message', (event: MessageEvent<WasmWorkerResponse>) => {
    const pending = inflight.get(event.data.id);
    if (!pending) return;
    inflight.delete(event.data.id);
    if (event.data.ok) {
      pending.resolve(event.data.bundle);
    } else {
      pending.reject(new WasmCompileError(422, 'wasm_compile_error', event.data.error));
    }
  });
  worker.addEventListener('error', (event) => {
    const err = new WasmCompileError(
      500,
      'wasm_worker_error',
      event.message || 'The browser WASM compiler worker failed.',
    );
    for (const pending of inflight.values()) pending.reject(err);
    inflight.clear();
    worker.terminate();
    workerInstance = undefined;
  });
  workerInstance = worker;
  return worker;
}

/**
 * Where the compiler lives. A host that publishes it under a content-hashed name (ael.sh serves
 * `/assets/ael-wasm-<hash>.wasm`, cached for a year) passes that path as `VITE_AEL_WASM_URL` at
 * build time; otherwise it sits beside the app.
 */
function defaultWasmUrl(): string {
  const base = import.meta.env.BASE_URL ?? '/';
  const pinned: string | undefined = import.meta.env.VITE_AEL_WASM_URL;
  return new URL(pinned || `${base}ael-wasm.wasm`, globalThis.location?.href ?? 'https://ael.sh/')
    .href;
}

/** Compile an in-memory `.ael/` file map in the background WASM worker. */
export async function compileSpecFiles(
  files: Record<string, Uint8Array>,
  meta: CompileMeta = {},
  wasmUrl = defaultWasmUrl(),
): Promise<WasmBundle> {
  const worker = getWorker();
  const id = nextRequestId++;
  const raw = await new Promise<unknown>((resolve, reject) => {
    inflight.set(id, { resolve, reject });
    const request: WasmWorkerRequest = { id, wasmUrl, files, meta };
    worker.postMessage(request);
  });
  return WasmBundle.parse(raw);
}

const bundleCache = new Map<string, Promise<WasmBundle>>();

/** Fetch `.ael/` from GitHub and compile it in-browser, caching the bundle per workspace ID. */
export function loadGithubWasmBundle(ws: string): Promise<WasmBundle> {
  const cached = bundleCache.get(ws);
  if (cached !== undefined) return cached;

  const commit = parseGithubWorkspace(ws);
  if (!commit) {
    return Promise.reject(
      new WasmCompileError(400, 'invalid_workspace', `Invalid GitHub workspace ID: ${ws}`),
    );
  }

  const pending = (async () => {
    try {
      const files = await fetchGithubSpecFiles(commit);
      return await compileSpecFiles(files, { sha: commit.sha });
    } catch (error: unknown) {
      if (error instanceof GithubFetchError) {
        throw new WasmCompileError(error.status, error.code, error.message);
      }
      throw error;
    }
  })().catch((error: unknown) => {
    bundleCache.delete(ws);
    throw error;
  });

  bundleCache.set(ws, pending);
  return pending;
}

/**
 * Resolve any Workbench static API endpoint against a compiled `WasmBundle`.
 * Mirrors `staticResponse` in `api.ts` so every Workbench view works identically.
 */
export function resolveBundleEndpoint(
  bundle: WasmBundle,
  endpoint: string,
  encodedKey: string | undefined,
  params: URLSearchParams,
): unknown {
  const unavailable = () =>
    new WasmCompileError(400, 'snapshot_unavailable', 'Unavailable in browser WASM mode.');

  switch (endpoint) {
    case 'graph':
      return bundle.graph;
    case 'map':
      return bundle.map;
    case 'check':
      return bundle.check;
    case 'scan':
      return bundle.scan;
    case 'revisions':
      return bundle.revisions;
    case 'git':
      return bundle.git;
    case 'anchors':
      return bundle.anchors;
    case 'index':
      return bundle.index;
    case 'context':
    case 'history': {
      if (encodedKey === undefined) throw unavailable();
      const key = decodeURIComponent(encodedKey);
      const idx = bundle.index.entities[key];
      const entity = idx === undefined ? undefined : bundle.entities[idx];
      if (!entity) throw unavailable();
      if (endpoint === 'history') return entity.history;
      return params.get('format') === 'markdown' ? entity.context : entity.context.envelope;
    }
    case 'source':
    case 'contract': {
      const file = params.get('file');
      if (file === null) throw unavailable();
      const entry = bundle.index.files[file];
      if (!entry) throw unavailable();
      if (endpoint === 'source') {
        if (!entry.hasSource) throw unavailable();
        const start = Number(params.get('start'));
        const requestedEnd = Number(params.get('end'));
        if (
          !Number.isSafeInteger(start) ||
          !Number.isSafeInteger(requestedEnd) ||
          start < 1 ||
          requestedEnd < start
        ) {
          throw unavailable();
        }
        const lines = bundle.sources[String(entry.index)];
        if (!lines) throw unavailable();
        const end = Math.min(requestedEnd, start + 399, lines.length);
        return { file, start, end, total: lines.length, lines: lines.slice(start - 1, end) };
      }
      const fileBundle = bundle.files[entry.index];
      if (!fileBundle) throw unavailable();
      return fileBundle.contract;
    }
    default:
      throw unavailable();
  }
}
