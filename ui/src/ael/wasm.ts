// Lazy browser-side WASM compiler client: compiles a GitHub workspace's `.ael/` into the snapshot
// bundle `wasmBundleChunks` serves. Only spawns the Web Worker and downloads `ael-wasm.wasm` when
// a GitHub workspace is opened.
import { z } from 'zod';
import { cached } from './cache';
import { ApiError } from './errors';
import { fetchGithubSpecFiles, parseGithubWorkspace } from './github';
import {
  CheckReport,
  GitRevisions,
  GitState,
  GraphReport,
  MapReport,
  RepoScan,
  ResolvedAnchor,
  safeRecord,
} from './schema';
import { EntitySnapshot, FileSnapshot, SnapshotIndex, SourceLines } from './snapshot';
import type { CompileMeta } from './wasiRunner';
import type { WasmWorkerRequest, WasmWorkerResponse } from './wasm.worker';

export const WasmBundle = z.strictObject({
  graph: GraphReport,
  map: MapReport,
  check: CheckReport,
  scan: RepoScan,
  revisions: GitRevisions,
  git: GitState,
  anchors: z.array(ResolvedAnchor),
  index: SnapshotIndex,
  entities: z.array(EntitySnapshot),
  files: z.array(FileSnapshot),
  sources: safeRecord(SourceLines),
});

export type WasmBundle = z.infer<typeof WasmBundle>;

let workerInstance: Worker | undefined;
let nextRequestId = 1;
const inflight = new Map<
  number,
  { resolve: (bundle: unknown) => void; reject: (error: Error) => void }
>();

const workerError = (message: string, options?: ErrorOptions) =>
  new ApiError(500, 'wasm_worker_error', message, options);

function getWorker(): Worker {
  if (workerInstance !== undefined) {
    return workerInstance;
  }
  const worker = new Worker(new URL('./wasm.worker.ts', import.meta.url), {
    type: 'module',
  });
  // A crashed worker, or one whose reply could not be deserialized, may never answer: reject
  // every pending request and retire it, so the next compilation starts a fresh one.
  const retire = (error: ApiError) => {
    for (const pending of inflight.values()) {
      pending.reject(error);
    }
    inflight.clear();
    worker.terminate();
    if (workerInstance === worker) {
      workerInstance = undefined;
    }
  };
  worker.addEventListener('message', (event: MessageEvent<WasmWorkerResponse>) => {
    const pending = inflight.get(event.data.id);
    if (!pending) {
      return;
    }
    inflight.delete(event.data.id);
    if (event.data.ok) {
      pending.resolve(event.data.bundle);
    } else {
      pending.reject(new ApiError(422, 'wasm_compile_error', event.data.error));
    }
  });
  worker.addEventListener('messageerror', () => {
    retire(workerError('The browser WASM compiler sent a reply that could not be read.'));
  });
  worker.addEventListener('error', (event) => {
    retire(workerError(event.message || 'The browser WASM compiler worker failed.'));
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
async function compileSpecFiles(
  files: Record<string, Uint8Array>,
  meta: CompileMeta = {},
  wasmUrl = defaultWasmUrl(),
): Promise<WasmBundle> {
  const worker = getWorker();
  const id = nextRequestId++;
  const raw = await new Promise<unknown>((resolve, reject) => {
    inflight.set(id, { resolve, reject });
    const request: WasmWorkerRequest = { id, wasmUrl, files, meta };
    try {
      worker.postMessage(request);
    } catch (cause: unknown) {
      inflight.delete(id);
      reject(workerError('Could not send the specification to the WASM compiler.', { cause }));
    }
  });
  return WasmBundle.parse(raw);
}

/**
 * Each workspace's bundle, compiled once: concurrent reads share it, a failure is retried on the
 * next read. GitHub failures arrive as `GithubFetchError`, an `ApiError`.
 */
const compiledBundle = cached(async (ws: string): Promise<WasmBundle> => {
  const commit = parseGithubWorkspace(ws);
  if (!commit) {
    throw new ApiError(400, 'invalid_workspace', `Invalid GitHub workspace ID: ${ws}`);
  }
  const files = await fetchGithubSpecFiles(commit);
  return compileSpecFiles(files, { sha: commit.sha });
});

/** Fetch `.ael/` from GitHub and compile it in-browser, caching the bundle per workspace ID. */
export function loadGithubWasmBundle(ws: string): Promise<WasmBundle> {
  return compiledBundle(ws);
}
