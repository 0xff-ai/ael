// The snapshot `ael export` writes (`crates/ael-cli/src/export.rs`): one JSON Lines file holding
// every chunk a Pages export publishes as a file of its own. The first line is a header; each
// other line is `{"path": <chunk>, "data": …}`, parsed when its chunk is first read.
import { z } from 'zod';
import { ApiError } from './errors';

/** The file format this Workbench reads. */
const FORMAT = 'ael-workbench';
const VERSION = 1;

const Header = z.object({
  format: z.literal(FORMAT),
  version: z.number().int(),
  records: z.number().int().nonnegative(),
});

const Position = z.number().int().nonnegative();
const PooledList = z.strictObject({ $list: z.array(Position) });
const PooledLines = z.strictObject({ $lines: z.array(Position) });

const invalid = (message: string, cause?: unknown) =>
  new ApiError(502, 'invalid_response', message, { cause });

function parse(line: string): unknown {
  try {
    const value: unknown = JSON.parse(line);
    return value;
  } catch (cause: unknown) {
    throw invalid('The snapshot holds a line that is not JSON.', cause);
  }
}

/** A line's chunk name. The writer puts it first, so `data` stays unparsed. */
function pathOf(line: string): string {
  const path = /^\{"path":"([^"\\]+)","data":/.exec(line)?.[1];
  if (path === undefined) {
    throw invalid('The snapshot holds a line without a chunk name.');
  }
  return path;
}

/** Undo `Pool::encode`: put the shared lists and texts of an entity chunk back in place. */
function resolvePooled(value: unknown, pool: readonly unknown[]): unknown {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    return value;
  }
  const at = (position: number) => {
    if (position >= pool.length) {
      throw invalid('The snapshot refers to a value it does not hold.');
    }
    return pool[position];
  };
  const list = PooledList.safeParse(value);
  if (list.success) {
    return list.data.$list.map(at);
  }
  const lines = PooledLines.safeParse(value);
  if (lines.success) {
    return lines.data.$lines.map(at).join('\n');
  }
  return Object.fromEntries(
    Object.entries(value).map(([name, field]) => [name, resolvePooled(field, pool)]),
  );
}

/** The chunks of an exported file's `text`, by name; `undefined` for one it does not hold. */
export function jsonlChunks(text: string): (path: string) => unknown {
  const [first = '', ...rest] = text.split('\n');
  const header = Header.safeParse(parse(first));
  if (!header.success) {
    throw invalid('This file is not an AEL Workbench export.', header.error);
  }
  if (header.data.version !== VERSION) {
    throw invalid(`This Workbench cannot read export version ${header.data.version}.`);
  }
  const lines = new Map(rest.filter((line) => line !== '').map((line) => [pathOf(line), line]));
  if (lines.size !== header.data.records) {
    throw invalid('The snapshot is incomplete.');
  }

  const Row = z.object({ data: z.unknown() });
  const read = (path: string): unknown => {
    const line = lines.get(path);
    return line === undefined ? undefined : Row.parse(parse(line)).data;
  };
  const pools = new Map<string, readonly unknown[]>();
  const poolOf = (workspace: string) => {
    const known = pools.get(workspace);
    if (known !== undefined) {
      return known;
    }
    const pool = z.array(z.unknown()).parse(read(`${workspace}/pool`));
    pools.set(workspace, pool);
    return pool;
  };
  return (path) => {
    const chunk = read(path);
    const workspace = /^(w\/[^/]+)\/entity\/\d+$/.exec(path)?.[1];
    return chunk === undefined || workspace === undefined
      ? chunk
      : resolvePooled(chunk, poolOf(workspace));
  };
}
