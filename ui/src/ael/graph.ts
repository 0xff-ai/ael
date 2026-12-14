// A read-only index over `show "" --json`. Edges come from the engine's `incoming` and
// `outgoing`; nothing here derives a relation from entity bodies.
import { byKey, type EntityKey, type EntityKind, keyOf } from './keys';
import type {
  CompiledView,
  Edge,
  EdgeRel,
  GraphReport,
  PackRecord,
  ShowEntityDetail,
} from './schema';

/** One Draft 2020-12 JSON Schema document extracted from KCL (`$defs`, `properties`, `x-ael-*`). */
export type PackSchema = Readonly<Record<string, unknown>>;

export interface Graph {
  /** Every entity in KIND_ORDER, then by id. */
  all: ShowEntityDetail[];
  compileErrors: readonly string[];
  /** Uniform compiled pack records across all enabled packs. */
  packRecords: readonly PackRecord[];
  /** Compile-cached named KCL views (e.g. `work.ready`). */
  views: readonly CompiledView[];
  /** Effective KCL-derived Draft 2020-12 JSON Schemas keyed by schema name (e.g. `ext.WorkItem`). */
  packSchemas: Readonly<Record<string, PackSchema>>;
  get(key: EntityKey | string): ShowEntityDetail | undefined;
  byKind(kind: EntityKind): ShowEntityDetail[];
  outgoing(key: EntityKey | string, rel?: EdgeRel): Edge[];
  incoming(key: EntityKey | string, rel?: EdgeRel): Edge[];
  /** Reverse-indexed pack records referencing `key` in any `ael.Ref` field. */
  packRecordsFor(key: EntityKey | string): PackRecord[];
  /** Pack records matching either `base_schema` or concrete `schema`. */
  packRecordsBySchema(schema: string): PackRecord[];
  /** Look up the effective KCL JSON Schema for a pack schema or fall back to its base schema. */
  packSchema(schema: string, baseSchema?: string): PackSchema | undefined;
  /** Components whose `parent` is `component`, in `all` order. */
  children(component: EntityKey): ShowEntityDetail[];
}

const byOrder = (a: ShowEntityDetail, b: ShowEntityDetail): number =>
  byKey(a.entity.key, b.entity.key);

const str = (key: EntityKey | string): string => (typeof key === 'string' ? key : keyOf(key));

export const buildGraph = (r: GraphReport): Graph => {
  const all = [...r.matches].sort(byOrder);
  const index = new Map(all.map((d) => [keyOf(d.entity.key), d]));
  const kinds = Map.groupBy(all, (d) => d.entity.key.kind);
  const packRecords = r.pack_records ?? [];
  const reversePackRefs = r.reverse_pack_refs ?? {};
  const views = r.views ?? [];
  // The engine types `pack_schemas` as arbitrary JSON; every value is a schema document.
  const packSchemas = (r.pack_schemas ?? {}) as Readonly<Record<string, PackSchema>>;
  const edges = (list: Edge[] | undefined, rel: EdgeRel | undefined) =>
    rel === undefined ? (list ?? []) : (list ?? []).filter((e) => e.rel === rel);
  const children = new Map<string, ShowEntityDetail[]>();
  const graph: Graph = {
    all,
    compileErrors: r.compile_errors ?? [],
    packRecords,
    views,
    packSchemas,
    get: (key) => index.get(str(key)),
    byKind: (kind) => kinds.get(kind) ?? [],
    outgoing: (key, rel) => edges(index.get(str(key))?.outgoing, rel),
    incoming: (key, rel) => edges(index.get(str(key))?.incoming, rel),
    packRecordsFor: (key) =>
      (reversePackRefs[str(key)] ?? [])
        .map((i) => packRecords[i])
        .filter((rec): rec is PackRecord => rec !== undefined),
    packRecordsBySchema: (schema) =>
      packRecords.filter((rec) => rec.base_schema === schema || rec.schema === schema),
    packSchema: (schema, baseSchema) =>
      packSchemas[schema] ?? (baseSchema === undefined ? undefined : packSchemas[baseSchema]),
    // Once per component: a map's projection asks for the same children many times over.
    children: (component) => {
      const key = str(component);
      let list = children.get(key);
      if (list === undefined) {
        const srcs = new Set(graph.incoming(component, 'parent').map((e) => keyOf(e.src)));
        list = all.filter((d) => srcs.has(keyOf(d.entity.key)));
        children.set(key, list);
      }
      return [...list];
    },
  };
  return graph;
};

/** Entities with code or verifiers to anchor: the only ones with resolved anchors. */
export const anchoredKeys = (graph: Graph): string[] =>
  graph.all.flatMap((d) =>
    (d.impl_binding?.code?.length ?? 0) + (d.impl_binding?.verified_by?.length ?? 0) > 0
      ? [keyOf(d.entity.key)]
      : [],
  );
