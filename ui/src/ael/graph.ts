// A read-only index over `show "" --json`. Edges come from the engine's `incoming` and
// `outgoing`; nothing here derives a relation from entity bodies.
import type { EntityKey, EntityKind } from './keys';
import { byKey, keyOf } from './keys';
import type { Edge, EdgeRel, GraphReport, ShowEntityDetail } from './schema';

export interface Graph {
  /** Every entity in KIND_ORDER, then by id. */
  all: ShowEntityDetail[];
  compileErrors: readonly string[];
  get(key: EntityKey | string): ShowEntityDetail | undefined;
  byKind(kind: EntityKind): ShowEntityDetail[];
  outgoing(key: EntityKey | string, rel?: EdgeRel): Edge[];
  incoming(key: EntityKey | string, rel?: EdgeRel): Edge[];
  /** Components whose `parent` is `component`, in `all` order. */
  children(component: EntityKey): ShowEntityDetail[];
}

const byOrder = (a: ShowEntityDetail, b: ShowEntityDetail): number =>
  byKey(a.entity.key, b.entity.key);

const str = (key: EntityKey | string): string => (typeof key === 'string' ? key : keyOf(key));

export const buildGraph = (graphReport: GraphReport): Graph => {
  const all = graphReport.matches.toSorted(byOrder);
  const index = new Map(all.map((d) => [keyOf(d.entity.key), d]));
  const kinds = Map.groupBy(all, (d) => d.entity.key.kind);
  const edges = (list: Edge[] | undefined, rel: EdgeRel | undefined) =>
    rel === undefined ? (list ?? []) : (list ?? []).filter((e) => e.rel === rel);
  const children = new Map<string, ShowEntityDetail[]>();
  const graph: Graph = {
    all,
    compileErrors: graphReport.compile_errors ?? [],
    get: (key) => index.get(str(key)),
    byKind: (kind) => kinds.get(kind) ?? [],
    outgoing: (key, rel) => edges(index.get(str(key))?.outgoing, rel),
    incoming: (key, rel) => edges(index.get(str(key))?.incoming, rel),
    // Once per component: a map's projection asks for the same children many times over.
    children: (component) => {
      const key = str(component);
      let list = children.get(key);
      if (list === undefined) {
        const srcs = new Set(graph.incoming(component, 'parent').map((e) => keyOf(e.src)));
        list = all.filter(
          (d) => d.entity.key.kind === 'component' && srcs.has(keyOf(d.entity.key)),
        );
        children.set(key, list);
      }
      return [...list];
    },
  };
  return graph;
};

/** Entities with code or verifiers to anchor: the only ones with resolved anchors. */
export const anchoredKeys = (graph: Graph): string[] =>
  graph.all.flatMap((detail) =>
    (detail.impl_binding?.code?.length ?? 0) + (detail.impl_binding?.verifiers?.length ?? 0) > 0
      ? [keyOf(detail.entity.key)]
      : [],
  );

/** Declaration order: file, then line; entities without a location last, by id. */
export function byDeclaration(
  { entity: a }: ShowEntityDetail,
  { entity: b }: ShowEntityDetail,
): number {
  if (a.loc === undefined || b.loc === undefined) {
    return (
      Number(a.loc === undefined) - Number(b.loc === undefined) || a.key.id.localeCompare(b.key.id)
    );
  }
  return a.loc.file.localeCompare(b.loc.file) || a.loc.line - b.loc.line;
}
