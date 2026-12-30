import { readdirSync, readFileSync } from 'node:fs';
import { join, posix } from 'node:path';
import type { ZodType } from 'zod';
import type { Graph } from '../ael/graph';
import { buildGraph } from '../ael/graph';
import { GraphReport } from '../ael/schema';

export { WORKSPACES } from './globalSetup';

const rawDir = process.env.AEL_LIVE_CAPTURES;
if (!rawDir) {
  throw new Error(
    'AEL_LIVE_CAPTURES is not set; live captures must be populated by Vitest globalSetup',
  );
}
const dir: string = rawDir;

function walkFiles(root: string, prefix = ''): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    const rel = prefix ? posix.join(prefix, entry.name) : entry.name;
    if (entry.isDirectory()) {
      out.push(...walkFiles(join(root, entry.name), rel));
    } else if (entry.isFile()) {
      out.push(rel);
    }
  }
  return out;
}

/** Capture paths relative to the live capture directory, sorted. */
export const fixturePaths: readonly string[] = walkFiles(dir).sort();

/** Parsed live capture at `path`. */
export function fixture<T>(path: string, schema: ZodType<T>): T {
  const raw = readFileSync(join(dir, path), 'utf8');
  return schema.parse(JSON.parse(raw));
}

const graphs = new Map<string, Graph>();

/** Graph of a workspace or scenario from live captures. */
export function fixtureGraph(ws: string): Graph {
  let cachedGraph = graphs.get(ws);
  if (cachedGraph === undefined) {
    cachedGraph = buildGraph(fixture(`${ws}/graph.json`, GraphReport));
    graphs.set(ws, cachedGraph);
  }
  return cachedGraph;
}
