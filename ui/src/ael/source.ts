// Assembling a whole file from the capped `/source` slices `ael serve` hands out. Shared by the
// Workbench's live reader and `scripts/export-static-demo.mjs`, which runs this module under Node's
// type stripping: keep it free of runtime imports.
import type { SourceSlice } from './schema';

/** Lines a single source slice hands out at most, as the server caps `/source`. */
export const SOURCE_CHUNK = 400;

/** Slice requests one full-source read keeps in flight at most. */
const SOURCE_CONCURRENCY = 6;

/** A 1-based inclusive line range. */
export interface LineRange {
  start: number;
  end: number;
}

/** A whole file's lines. */
export interface FullSource {
  file: string;
  lines: readonly string[];
}

/**
 * `file` as the engine names it: backslashes as slashes and leading `./` dropped, like
 * `ael_ast::normalize_repo_path`. A rooted path stays as it is, for the server to refuse.
 */
export function normalizeSourcePath(file: string): string {
  if (file.startsWith('/') || file.startsWith('\\')) return file;
  let path = file.replaceAll('\\', '/');
  while (path.startsWith('./') || path.startsWith('/')) {
    path = path.slice(path.startsWith('./') ? 2 : 1);
  }
  return path;
}

/**
 * The 1-based inclusive ranges still to fetch once lines `1..after` are in, `size` lines each,
 * up to `total`.
 */
export function sourceChunks(after: number, total: number, size = SOURCE_CHUNK): LineRange[] {
  const step = Math.max(1, size);
  const out: LineRange[] = [];
  for (let start = after + 1; start <= total; start += step) {
    out.push({ start, end: Math.min(total, start + step - 1) });
  }
  return out;
}

/**
 * `run` over `items` with at most `limit` calls in flight, results in item order. The first
 * failure rejects, stops further calls from starting, and aborts the signal passed to siblings.
 */
export async function mapBounded<T, R>(
  items: readonly T[],
  limit: number,
  run: (item: T, signal: AbortSignal) => Promise<R>,
  signal?: AbortSignal,
): Promise<R[]> {
  if (signal?.aborted) {
    throw signal.reason ?? new DOMException('Aborted', 'AbortError');
  }
  const controller = new AbortController();
  const onParentAbort = () => controller.abort(signal?.reason);
  signal?.addEventListener('abort', onParentAbort, { once: true });
  const queue = items.entries();
  const results: R[] = [];
  let failed = false;
  async function drain() {
    for (const [index, item] of queue) {
      if (failed || controller.signal.aborted) return;
      try {
        results[index] = await run(item, controller.signal);
      } catch (error: unknown) {
        failed = true;
        controller.abort(error);
        throw error;
      }
    }
  }
  const workers = Math.max(1, Math.min(limit, items.length));
  try {
    await Promise.all(Array.from({ length: workers }, drain));
    return results;
  } finally {
    signal?.removeEventListener('abort', onParentAbort);
  }
}

/**
 * Every line of `expectedFile` (or of the file the first slice names). The first slice sets the
 * total and the server's slice size. Fetch disjoint ranges, `concurrency` at a time, completing a
 * short response inside its own range so the results stay in file order. `fetchSlice` must ask
 * for `normalizeSourcePath(expectedFile)`, the name every slice has to carry.
 */
export async function loadFullSource(
  fetchSlice: (start: number, end: number) => Promise<SourceSlice>,
  expectedFile?: string,
  concurrency = SOURCE_CONCURRENCY,
): Promise<FullSource> {
  const first = await fetchSlice(1, SOURCE_CHUNK);
  const file = expectedFile === undefined ? first.file : normalizeSourcePath(expectedFile);
  const { total } = first;

  function validate(slice: SourceSlice, start: number, end: number) {
    if (
      slice.file !== file ||
      slice.total !== total ||
      !Number.isSafeInteger(total) ||
      total < 0 ||
      slice.start !== start ||
      slice.end > Math.min(end, total) ||
      (total > 0 && slice.end < start) ||
      slice.lines.length !== slice.end - start + 1
    ) {
      throw new Error(`Inconsistent source slice for ${file} at ${start}..${end}`);
    }
  }

  async function readRange({ start, end }: LineRange) {
    const lines: string[] = [];
    while (start <= end) {
      const slice = await fetchSlice(start, end);
      validate(slice, start, end);
      lines.push(...slice.lines);
      start = slice.end + 1;
    }
    return lines;
  }

  validate(first, 1, SOURCE_CHUNK);
  const ranges = sourceChunks(first.end, total, first.lines.length);
  const rest = await mapBounded(ranges, concurrency, readRange);
  return { file, lines: [first.lines, ...rest].flat() };
}
