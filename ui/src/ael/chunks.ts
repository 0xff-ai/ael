// The chunked snapshot both offline backends serve: the JSON chunks a GitHub Pages export
// publishes, and the in-memory bundle the browser WASI compiler returns for a GitHub workspace.
// One resolver (`resolveFromChunks` in `transport.ts`) answers every query from either.
import type { z } from 'zod';
import { cached } from './cache';
import { snapshotUnavailable } from './errors';
import type { ResolvedAnchor } from './schema';
import { WorkspacesReport } from './schema';
import { EntitySnapshot, FileSnapshot, SnapshotIndex, SourceLines } from './snapshot';
import { WasmBundle } from './wasm';

/** The whole-workspace reports every backend answers as they are. */
export type ReportKind = 'graph' | 'map' | 'check' | 'scan' | 'revisions' | 'git';

/** Each report's schema, shared with the bundle a GitHub workspace compiles to. */
export const REPORT_SCHEMAS: { [K in ReportKind]: z.ZodType<WasmBundle[K]> } = WasmBundle.shape;

/**
 * One workspace's snapshot, read a chunk at a time. Entities and files are addressed by the
 * position `readIndex` maps their key to. Missing chunks reject with `snapshot_unavailable`
 * and `unavailableMessage`, except for optional source.
 */
export interface SnapshotChunks {
  /** Why this backend cannot answer, shown wherever a query is refused. */
  readonly unavailableMessage: string;
  readReport<K extends ReportKind>(kind: K): Promise<WasmBundle[K]>;
  /** Entity keys and file paths to their chunk positions. */
  readIndex(): Promise<SnapshotIndex>;
  readEntity(index: number): Promise<EntitySnapshot>;
  readFile(index: number): Promise<FileSnapshot>;
  /** A file's lines, or `undefined` when its source was not exported. */
  readSource(index: number): Promise<readonly string[] | undefined>;
  /** Every resolved anchor of every entity. */
  readAnchors(): Promise<readonly ResolvedAnchor[]>;
}

/** Each report's cached reader, created on its first read. */
type ReportReaders<K extends ReportKind = ReportKind> = { [P in K]?: () => Promise<WasmBundle[P]> };

/** The directory of `ws`'s chunks, or `undefined` for a name that could leave `w/`. */
function workspaceRoot(ws: string): string | undefined {
  if (ws === '' || ws === '.' || ws === '..' || /[/\\]/.test(ws)) {
    return undefined;
  }
  return `w/${encodeURIComponent(ws)}/`;
}

/**
 * Only a listed workspace name may enter a chunk path, URL-encoded. Each workspace's chunk caches
 * live here, one set per name. The Pages fetcher returns `undefined` for a 404 and rejects other
 * failures, including malformed JSON.
 */
export function pagesSnapshot(fetchChunk: (path: string) => Promise<unknown>) {
  const unavailableMessage = 'Unavailable in this snapshot.';
  const read = async <T>(path: string, schema: z.ZodType<T>) => {
    const value = await fetchChunk(path);
    if (value === undefined) {
      throw snapshotUnavailable(unavailableMessage);
    }
    return schema.parse(value);
  };
  const readWorkspaces = cached(() => read('workspaces', WorkspacesReport));

  const workspace = cached(async (ws: string): Promise<SnapshotChunks> => {
    const root = workspaceRoot(ws);
    const { workspaces } = await readWorkspaces();
    if (root === undefined || !workspaces.includes(ws)) {
      throw snapshotUnavailable(unavailableMessage);
    }

    const reports: ReportReaders = {};
    return {
      unavailableMessage,
      readReport<K extends ReportKind>(kind: K) {
        const readers: ReportReaders<K> = reports;
        const schema: z.ZodType<WasmBundle[K]> = REPORT_SCHEMAS[kind];
        readers[kind] ??= cached(() => read(`${root}${kind}`, schema));
        return readers[kind]();
      },
      readIndex: cached(() => read(`${root}index`, SnapshotIndex)),
      readEntity: cached((index: number) => read(`${root}entity/${index}`, EntitySnapshot)),
      readFile: cached((index: number) => read(`${root}file/${index}`, FileSnapshot)),
      readSource: cached(async (index: number) => {
        const value = await fetchChunk(`${root}source/${index}`);
        return value === undefined ? undefined : SourceLines.parse(value);
      }),
      readAnchors: cached(() => read(`${root}anchors`, WasmBundle.shape.anchors)),
    };
  });
  return { readWorkspaces, workspace };
}

/** A compiled GitHub workspace, served straight from its validated in-memory bundle. */
export function wasmBundleChunks(bundle: WasmBundle): SnapshotChunks {
  const unavailableMessage = 'Unavailable in browser WASM mode.';
  const present = async <T>(value: T | undefined): Promise<T> => {
    if (value === undefined) {
      throw snapshotUnavailable(unavailableMessage);
    }
    return value;
  };
  const sources = bundle.sources;
  return {
    unavailableMessage,
    readReport: async (kind) => bundle[kind],
    readIndex: async () => bundle.index,
    readEntity: (index) => present(bundle.entities[index]),
    readFile: (index) => present(bundle.files[index]),
    readSource: async (index) => {
      const key = String(index);
      return Object.hasOwn(sources, key) ? sources[key] : undefined;
    },
    readAnchors: async () => bundle.anchors,
  };
}
