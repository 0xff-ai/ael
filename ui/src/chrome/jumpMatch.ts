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
const normalise = (text: string): string =>
  text
    .toLowerCase()
    .replace(/[_\s-]+/g, ' ')
    .trim();

/** Lower is better; undefined is no match. */
function rank(detail: ShowEntityDetail, normalisedQuery: string): number | undefined {
  const { key } = detail.entity;
  const title = normalise(titleOf(detail.entity).text);
  const id = normalise(key.id);
  const owner = normalise(ownerOf(detail.entity.body)?.id ?? '');
  const tiers = [
    [title, id, normalise(keyOf(key))].includes(normalisedQuery),
    title.startsWith(normalisedQuery) || id.startsWith(normalisedQuery),
    `${title} ${id}`.split(' ').some((word) => word.startsWith(normalisedQuery)),
    title.includes(normalisedQuery) || id.includes(normalisedQuery),
    owner.startsWith(normalisedQuery),
    key.kind.startsWith(normalisedQuery),
  ];
  const best = tiers.indexOf(true);
  return best === -1 ? undefined : best;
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
  const normalisedQuery = normalise(raw);
  if (normalisedQuery === '') {
    return graph.all
      .slice(0, JUMP_LIMIT)
      .map((detail) => ({ type: 'entity', key: keyOf(detail.entity.key), detail }));
  }
  const entities = graph.all
    .flatMap((detail, order) => {
      const score = rank(detail, normalisedQuery);
      return score === undefined ? [] : [{ r: score, order, detail }];
    })
    .sort((a, b) => a.r - b.r || a.order - b.order)
    .map(({ detail }): JumpItem => ({ type: 'entity', key: keyOf(detail.entity.key), detail }));
  const rules = Rule.options
    .filter((rule) => normalise(rule).includes(normalisedQuery))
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
