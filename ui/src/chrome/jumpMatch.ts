// Jump's matcher: runs on every keystroke over the in-memory graph, so it is a pure function
// with no index to build. Entities rank by how well the query names them, then their owner or kind; rule codes follow;
// a leading `/` switches to files.
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { ownerOf, Rule } from '../ael/schema';
import { titleOf } from '../ael/title';

export type JumpItem =
  | { type: 'entity'; key: string; detail: ShowEntityDetail }
  /** Workspace-relative. */
  | { type: 'file'; path: string }
  | { type: 'rule'; rule: Rule };

/** Rows a query can return; the list scrolls past the 12 it shows. */
export const JUMP_LIMIT = 50;

/** Case, `_`, `-` and runs of spaces are not significant: "run check" names `run_check`. */
const normalise = (s: string): string =>
  s
    .toLowerCase()
    .replace(/[_\s-]+/g, ' ')
    .trim();

/** Lower is better; undefined is no match. */
function rank(d: ShowEntityDetail, q: string): number | undefined {
  const { key } = d.entity;
  const title = normalise(titleOf(d.entity).text);
  const id = normalise(key.id);
  if (title === q || id === q || normalise(keyOf(key)) === q) {
    return 0;
  }
  if (title.startsWith(q) || id.startsWith(q)) {
    return 1;
  }
  if (`${title} ${id}`.split(' ').some((w) => w.startsWith(q))) {
    return 2;
  }
  if (title.includes(q) || id.includes(q)) {
    return 3;
  }
  if (normalise(ownerOf(d.entity.body)?.id ?? '').startsWith(q)) {
    return 4;
  }
  if (key.kind.startsWith(q)) {
    return 5;
  }
  return undefined;
}

export function jumpResults(
  graph: Graph,
  query: string,
  extraFiles: readonly string[] = [],
): JumpItem[] {
  const raw = query.trim();
  if (raw.startsWith('/')) {
    return files(graph, raw.slice(1).trim(), extraFiles);
  }
  const q = normalise(raw);
  if (q === '') {
    return graph.all
      .slice(0, JUMP_LIMIT)
      .map((detail) => ({ type: 'entity', key: keyOf(detail.entity.key), detail }));
  }
  const entities = graph.all
    .flatMap((detail, order) => {
      const r = rank(detail, q);
      return r === undefined ? [] : [{ r, order, detail }];
    })
    .sort((a, b) => a.r - b.r || a.order - b.order)
    .map(({ detail }): JumpItem => ({ type: 'entity', key: keyOf(detail.entity.key), detail }));
  const rules = Rule.options
    .filter((rule) => normalise(rule).includes(q))
    .map((rule): JumpItem => ({ type: 'rule', rule }));
  return [...entities, ...rules].slice(0, JUMP_LIMIT);
}

/** The typed path (the file lens asks the engine about it), then known spec and source files that contain it. */
function files(graph: Graph, path: string, extraFiles: readonly string[]): JumpItem[] {
  if (path === '') {
    return [];
  }
  const needle = path.toLowerCase();
  const known = [
    ...new Set([
      ...graph.all.flatMap((d) => (d.entity.loc ? [d.entity.loc.file] : [])),
      ...extraFiles,
    ]),
  ]
    .filter((f) => f !== path && f.toLowerCase().includes(needle))
    .sort();
  return [path, ...known].slice(0, JUMP_LIMIT).map((p) => ({ type: 'file', path: p }));
}
