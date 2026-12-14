// Packs as the Workbench reads them: every opt-in pack's compiled records, indexed by nothing but
// the uniform envelope (`pack`, `schema`, `fields`, `refs`, `loc`). No pack is named here: a new
// pack, or a repo-local subclass in `.ael/ext/`, gets its tab, table, footprint and map placement
// from its records alone. The conventions the reading leans on are in `conventions.ts`.
import type { Graph } from '../ael/graph';
import { keyOf, parseKey } from '../ael/keys';
import type { CompiledView, PackRecord, SourceLoc } from '../ael/schema';
import {
  ENUM_MAX,
  GATE_FIELD,
  LIFECYCLE_FIELDS,
  OWN_SLOTS,
  PHASE_ORDER,
  type Phase,
  phaseOf,
  RANK_VALUE,
  rankNumber,
  STATEMENT_FIELDS,
  TARGET_FIELDS,
  TITLE_FIELDS,
  TOKEN,
} from './conventions';
import { type Footprint, footprintOf, type Reach } from './footprint';

/** A scalar a cell shows: lists of scalars stay lists. */
export type Value = string | number | boolean | readonly string[];

/** Entity references in one field: canonical `kind.id` keys. */
export interface RefField {
  field: string;
  keys: readonly string[];
}

/** Record references in one field: other records of the same pack, by row key. */
export interface LinkField {
  field: string;
  /** Row keys of the records named; an id no record of the pack has stays as `?id`. */
  rows: readonly string[];
}

export interface PackRow {
  /** Unique across every pack: `pack:id`, or for an id-less record its schema, target and ordinal. */
  key: string;
  /** The visible identifier: the record's id, else its first target's id. */
  id: string;
  /** The record declares its own id. */
  named: boolean;
  pack: string;
  /** The concrete schema (`ext.WorkItem`). */
  schema: string;
  /** The pack's schema it extends (`work.Item`). */
  base: string;
  title: string;
  statement?: string;
  lifecycle?: string;
  phase: Phase;
  rank?: string;
  /** Scalar and list fields, by name: what columns, facets and the query read. */
  values: Readonly<Record<string, Value>>;
  refs: readonly RefField[];
  links: readonly LinkField[];
  /** Gate fields set on the record (`blocked_when`). */
  gates: readonly string[];
  footprint: Footprint;
  loc?: SourceLoc;
  record: PackRecord;
}

export type FieldType = 'enum' | 'text' | 'number' | 'bool' | 'list' | 'ref' | 'link';

export interface FieldInfo {
  name: string;
  type: FieldType;
  /** An enum's values in reading order (a rank by number, a lifecycle by phase). */
  values: readonly string[];
  /** Records setting it. */
  set: number;
  /** KCL field doc comment from the effective pack JSON Schema, when available. */
  description?: string;
}

export interface PackView {
  /** `work.ready`. */
  name: string;
  description?: string;
  rows: ReadonlySet<string>;
}

export interface Pack {
  id: string;
  /**
   * Its mark's slot: its colour and glyph shape. A built-in pack with a mark of its own takes its
   * reserved slot (`OWN_SLOTS`, below zero); the rest count up from 0 in id order.
   */
  ordinal: number;
  /** Concrete schemas, most records first. */
  schemas: readonly string[];
  rows: readonly PackRow[];
  /** Every field any record sets, most-set first, the reserved ones excluded. */
  fields: readonly FieldInfo[];
  lifecycle?: string;
  rank?: string;
  /** What its records group by: a record link (a milestone) if any, else a low-cardinality enum. */
  group?: string;
  views: readonly PackView[];
}

export interface Packs {
  list: readonly Pack[];
  get(id: string): Pack | undefined;
  row(key: string): PackRow | undefined;
  /** Rows referencing `entity` (canonical key) in any ref field. */
  rowsFor(entity: string): readonly PackRow[];
  /** Rows whose footprint reaches `component`, with how. */
  rowsOn(component: string): readonly { row: PackRow; reach: Reach }[];
}

const isObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

/** `{id}` without `kind`: a reference to another record. */
const recordRef = (v: unknown): string | undefined =>
  isObject(v) && typeof v.id === 'string' && v.kind === undefined ? v.id : undefined;

const entityRef = (v: unknown): boolean =>
  isObject(v) && typeof v.id === 'string' && typeof v.kind === 'string';

const RESERVED = new Set<string>(['id', ...TITLE_FIELDS, ...STATEMENT_FIELDS]);

/** The schema's short name: `ext.WorkItem` → `WorkItem`. */
export const schemaName = (schema: string): string => schema.slice(schema.lastIndexOf('.') + 1);

/** An id or slug made readable: `align_lock_counts` → `align lock counts`. */
export const readable = (slug: string): string =>
  (slug.includes('::') ? slug.slice(slug.lastIndexOf('::') + 2) : slug).replaceAll('_', ' ').trim();

function firstString(fields: Record<string, unknown>, names: readonly string[]) {
  for (const name of names) {
    const v = fields[name];
    if (typeof v === 'string' && v.trim() !== '') return { name, value: v };
  }
  return undefined;
}

interface Draft {
  rec: PackRecord;
  values: Record<string, Value>;
  refs: RefField[];
  linkIds: { field: string; ids: string[] }[];
}

function draftOf(rec: PackRecord): Draft {
  const values: Record<string, Value> = {};
  const linkIds: Draft['linkIds'] = [];
  for (const [name, v] of Object.entries(rec.fields ?? {})) {
    if (name === 'id' || v === null || v === undefined) continue;
    if (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean') {
      values[name] = v;
      continue;
    }
    const list = Array.isArray(v) ? v : [v];
    const ids = list.map(recordRef).filter((id): id is string => id !== undefined);
    if (ids.length > 0 && ids.length === list.length) {
      linkIds.push({ field: name, ids });
      continue;
    }
    if (list.some(entityRef)) continue; // in `refs`
    if (Array.isArray(v) && v.every((x) => typeof x === 'string')) values[name] = v as string[];
  }
  const refs: RefField[] = Object.entries(rec.refs ?? {})
    .map(([field, keys]) => ({ field, keys: keys.map(keyOf) }))
    .filter((r) => r.keys.length > 0);
  return { rec, values, refs, linkIds };
}

function typeOf(name: string, seen: readonly Value[]): FieldType {
  if (seen.every((v) => typeof v === 'number')) return 'number';
  if (seen.every((v) => typeof v === 'boolean')) return 'bool';
  if (seen.some((v) => Array.isArray(v))) return 'list';
  const words = new Set(seen.map(String));
  const tokens = [...words].every((w) => TOKEN.test(w));
  if (tokens && (words.size <= ENUM_MAX || LIFECYCLE_FIELDS.includes(name as never))) return 'enum';
  return 'text';
}

function enumOrder(values: Iterable<string>, rank: boolean, lifecycle: boolean): string[] {
  const list = [...new Set(values)];
  if (rank) return list.sort((a, b) => rankNumber(a) - rankNumber(b));
  if (lifecycle) {
    return list.sort((a, b) => PHASE_ORDER.indexOf(phaseOf(a)) - PHASE_ORDER.indexOf(phaseOf(b)));
  }
  return list;
}

interface SchemaFieldMeta {
  type?: FieldType;
  enumValues?: readonly string[];
  description?: string;
  order: number;
}

function resolveSchemaNode(
  node: Record<string, unknown>,
  defs: Record<string, unknown>,
  depth = 0,
): Record<string, unknown> {
  if (depth > 8) return node;
  const ref = node.$ref;
  if (typeof ref === 'string' && ref.startsWith('#/$defs/')) {
    const target = defs[ref.slice('#/$defs/'.length)];
    if (isObject(target)) {
      const resolved = resolveSchemaNode(target, defs, depth + 1);
      // Keep property-level annotations (description, default, x-ael-*) alongside target shape.
      return { ...resolved, ...node, $ref: undefined };
    }
  }
  return node;
}

function refFieldKind(
  node: Record<string, unknown>,
  defs: Record<string, unknown>,
): 'ref' | 'link' | undefined {
  const ref = typeof node.$ref === 'string' ? node.$ref : undefined;
  const resolved = resolveSchemaNode(node, defs);
  const props = isObject(resolved.properties) ? resolved.properties : undefined;
  const hasId = props !== undefined && Object.hasOwn(props, 'id');
  const hasKind = props !== undefined && Object.hasOwn(props, 'kind');
  if (hasId && hasKind) return 'ref';
  if (hasId && !hasKind) return 'link';
  if (node['x-ael-ref'] === true || resolved['x-ael-ref'] === true) {
    const refKind = node['x-ael-ref-kind'] ?? resolved['x-ael-ref-kind'];
    if (typeof refKind === 'string' && refKind !== '') {
      // KCL emits `x-ael-ref-kind` for entity refs (`component`, `invariant`, …) AND pack refs (`milestone`, `item`).
      if (ref?.endsWith('/Ref') || ref?.endsWith('EntityRef')) return 'ref';
      return 'link';
    }
    return 'ref';
  }
  return undefined;
}

function classifySchemaProp(
  rawProp: Record<string, unknown>,
  defs: Record<string, unknown>,
): { type?: FieldType; enumValues?: readonly string[]; description?: string } {
  const description =
    typeof rawProp.description === 'string' && rawProp.description.trim() !== ''
      ? rawProp.description.trim()
      : undefined;
  const directRef = refFieldKind(rawProp, defs);
  if (directRef !== undefined) {
    return { type: directRef, ...(description === undefined ? {} : { description }) };
  }
  const prop = resolveSchemaNode(rawProp, defs);
  const resolvedDesc =
    description ??
    (typeof prop.description === 'string' && prop.description.trim() !== ''
      ? prop.description.trim()
      : undefined);
  const desc = resolvedDesc === undefined ? {} : { description: resolvedDesc };
  if (
    Array.isArray(prop.enum) &&
    prop.enum.length > 0 &&
    prop.enum.every((x) => typeof x === 'string')
  ) {
    return { type: 'enum', enumValues: prop.enum as string[], ...desc };
  }
  if (typeof prop.const === 'string') {
    return { type: 'enum', enumValues: [prop.const], ...desc };
  }
  if (prop.type === 'integer' || prop.type === 'number') {
    return { type: 'number', ...desc };
  }
  if (prop.type === 'boolean') {
    return { type: 'bool', ...desc };
  }
  if (prop.type === 'array') {
    const items = isObject(prop.items) ? prop.items : undefined;
    if (items !== undefined) {
      const itemRef = refFieldKind(items, defs);
      if (itemRef !== undefined) return { type: itemRef, ...desc };
    }
    return { type: 'list', ...desc };
  }
  if (prop.type === 'string') {
    return { type: 'text', ...desc };
  }
  return desc;
}

/** Merge effective KCL Draft 2020-12 JSON Schemas for a pack's schemas (most-frequent first). */
function schemaFieldsOf(graph: Graph, drafts: readonly Draft[]): Map<string, SchemaFieldMeta> {
  const counts = new Map<string, { schema: string; base: string; n: number }>();
  for (const d of drafts) {
    const prev = counts.get(d.rec.schema);
    counts.set(d.rec.schema, {
      schema: d.rec.schema,
      base: d.rec.base_schema,
      n: (prev?.n ?? 0) + 1,
    });
  }
  const orderedSchemas = [...counts.values()].sort(
    (a, b) => b.n - a.n || a.schema.localeCompare(b.schema),
  );
  const out = new Map<string, SchemaFieldMeta>();
  let nextOrder = 0;
  for (const { schema, base } of orderedSchemas) {
    const doc = graph.packSchema(schema, base);
    if (doc === undefined || !isObject(doc.properties)) continue;
    const defs = isObject(doc.$defs) ? doc.$defs : {};
    const fieldOrder = Array.isArray(doc['x-ael-field-order'])
      ? doc['x-ael-field-order'].filter((x): x is string => typeof x === 'string')
      : Object.keys(doc.properties);
    const propNames = [...new Set([...fieldOrder, ...Object.keys(doc.properties)])];
    for (const name of propNames) {
      if (RESERVED.has(name)) continue;
      const rawProp = doc.properties[name];
      if (!isObject(rawProp)) continue;
      const info = classifySchemaProp(rawProp, defs);
      const prev = out.get(name);
      if (prev === undefined) {
        out.set(name, { ...info, order: nextOrder++ });
      } else {
        const mergedEnums =
          prev.enumValues !== undefined || info.enumValues !== undefined
            ? [...new Set([...(prev.enumValues ?? []), ...(info.enumValues ?? [])])]
            : undefined;
        out.set(name, {
          ...(prev.type !== undefined
            ? { type: prev.type }
            : info.type !== undefined
              ? { type: info.type }
              : {}),
          ...(mergedEnums === undefined ? {} : { enumValues: mergedEnums }),
          ...(prev.description !== undefined
            ? { description: prev.description }
            : info.description !== undefined
              ? { description: info.description }
              : {}),
          order: prev.order,
        });
      }
    }
  }
  return out;
}

function fieldsOf(
  graph: Graph,
  drafts: readonly Draft[],
): {
  fields: FieldInfo[];
  lifecycle?: string;
  rank?: string;
} {
  const schemaMeta = schemaFieldsOf(graph, drafts);
  const seen = new Map<string, Value[]>();
  for (const d of drafts) {
    for (const [name, v] of Object.entries(d.values)) {
      if (!RESERVED.has(name)) seen.set(name, [...(seen.get(name) ?? []), v]);
    }
  }
  const refCounts = new Map<string, number>();
  const linkCounts = new Map<string, number>();
  for (const d of drafts) {
    for (const { field } of d.refs) refCounts.set(field, (refCounts.get(field) ?? 0) + 1);
    for (const { field } of d.linkIds) linkCounts.set(field, (linkCounts.get(field) ?? 0) + 1);
  }

  const allNames = new Set<string>([
    ...seen.keys(),
    ...refCounts.keys(),
    ...linkCounts.keys(),
    ...schemaMeta.keys(),
  ]);

  const types = new Map<string, FieldType>();
  for (const name of allNames) {
    const meta = schemaMeta.get(name);
    const vs = seen.get(name);
    if (refCounts.has(name)) {
      types.set(name, 'ref');
    } else if (linkCounts.has(name)) {
      types.set(name, 'link');
    } else if (meta?.type !== undefined) {
      // KCL declares base pack fields like `kind: str` on open base schemas; if no subclass
      // narrowed it to an enum, still let instance token inference detect enum-like fields.
      types.set(name, meta.type === 'text' && vs !== undefined ? typeOf(name, vs) : meta.type);
    } else if (vs !== undefined) {
      types.set(name, typeOf(name, vs));
    }
  }

  const lifecycle = LIFECYCLE_FIELDS.find((f) => types.get(f) === 'enum');
  const rank = [...types].find(([name, t]) => {
    if (t !== 'enum' || name === lifecycle) return false;
    const candidates = schemaMeta.get(name)?.enumValues ?? (seen.get(name) ?? []).map(String);
    return candidates.length > 0 && candidates.every((v) => RANK_VALUE.test(v));
  })?.[0];

  const fields: FieldInfo[] = [];
  for (const name of allNames) {
    const type = types.get(name);
    if (type === undefined) continue;
    const meta = schemaMeta.get(name);
    const vs = seen.get(name) ?? [];
    const set =
      type === 'ref'
        ? (refCounts.get(name) ?? 0)
        : type === 'link'
          ? (linkCounts.get(name) ?? 0)
          : vs.length;
    const values =
      type === 'enum'
        ? enumOrder(
            [...(meta?.enumValues ?? []), ...vs.map(String)],
            name === rank,
            name === lifecycle,
          )
        : type === 'list'
          ? [...new Set(vs.flatMap((v) => (Array.isArray(v) ? v : [String(v)])))].sort()
          : [];
    fields.push({
      name,
      type,
      values,
      set,
      ...(meta?.description === undefined ? {} : { description: meta.description }),
    });
  }

  fields.sort((a, b) => {
    const aSet = a.set > 0 ? 0 : 1;
    const bSet = b.set > 0 ? 0 : 1;
    if (aSet !== bSet) return aSet - bSet;
    const oa = schemaMeta.get(a.name)?.order;
    const ob = schemaMeta.get(b.name)?.order;
    if (oa !== undefined && ob !== undefined && oa !== ob) return oa - ob;
    if (oa !== undefined && ob === undefined) return -1;
    if (oa === undefined && ob !== undefined) return 1;
    return b.set - a.set || a.name.localeCompare(b.name);
  });
  return { fields, lifecycle, rank };
}

/** What a pack's records group by: shared record links first, then a small enum. */
function groupOf(
  fields: readonly FieldInfo[],
  rows: number,
  lifecycle?: string,
): string | undefined {
  const link = fields.find((f) => f.type === 'link');
  if (link !== undefined) return link.name;
  const small = fields.find(
    (f) =>
      f.type === 'enum' && f.name !== lifecycle && f.values.length > 1 && f.values.length < rows,
  );
  return small?.name ?? lifecycle;
}

function viewsOf(
  views: readonly CompiledView[],
  pack: string,
  rows: readonly PackRow[],
): PackView[] {
  const byId = new Map(rows.filter((r) => r.named).map((r) => [`${r.base}:${r.id}`, r.key]));
  const byIdAny = new Map(rows.filter((r) => r.named).map((r) => [r.id, r.key]));
  return views
    .filter(
      (v) =>
        v.name.startsWith(`${pack}.`) ||
        (v.records ?? []).some((q) => q.base_schema?.startsWith(`${pack}.`)),
    )
    .map((v) => ({
      name: v.name,
      ...(v.description === undefined || v.description === null
        ? {}
        : { description: v.description }),
      rows: new Set(
        (v.records ?? []).flatMap((q) => {
          const id = typeof q.id === 'string' ? q.id : undefined;
          if (id === undefined) return [];
          const key = byId.get(`${q.base_schema}:${id}`) ?? byIdAny.get(id);
          return key === undefined ? [] : [key];
        }),
      ),
    }));
}

/** Every pack's records, read from the graph. */
export function packsOf(graph: Graph): Packs {
  const byPack = Map.groupBy(graph.packRecords, (r) => String(r.pack));
  const ids = [...byPack.keys()].sort();
  const rowIndex = new Map<string, PackRow>();
  let next = 0;
  const list: Pack[] = ids.map((id) => {
    const ordinal = OWN_SLOTS[id] ?? next++;
    const drafts = (byPack.get(id) ?? []).map(draftOf);
    const { fields, lifecycle, rank } = fieldsOf(graph, drafts);
    const used = new Map<string, number>();
    const rows = drafts.map((d): PackRow => {
      const { rec } = d;
      const fieldsRaw = (rec.fields ?? {}) as Record<string, unknown>;
      const own = typeof rec.id === 'string' && rec.id !== '' ? rec.id : undefined;
      const named = TARGET_FIELDS.map((f) => d.refs.find((r) => r.field === f)).find(Boolean);
      const target = (named ?? d.refs[0])?.keys[0];
      const targetId = target === undefined ? undefined : (parseKey(target)?.id ?? target);
      const short = targetId?.slice(targetId.lastIndexOf(':') + 1);
      const base = own ?? short ?? schemaName(rec.schema).toLowerCase();
      const stem = own === undefined ? `${id}:${rec.schema}@${base}` : `${id}:${own}`;
      const n = used.get(stem) ?? 0;
      used.set(stem, n + 1);
      const key = n === 0 ? stem : `${stem}#${n + 1}`;
      const title = firstString(fieldsRaw, TITLE_FIELDS)?.value;
      const statement = firstString(fieldsRaw, STATEMENT_FIELDS)?.value;
      const lifeValue = lifecycle === undefined ? undefined : d.values[lifecycle];
      const rankValue = rank === undefined ? undefined : d.values[rank];
      return {
        key,
        id: base,
        named: own !== undefined,
        pack: id,
        schema: rec.schema,
        base: rec.base_schema,
        // An id-less record is its schema on its target: `Bind run check`.
        title:
          title ??
          (own === undefined
            ? `${schemaName(rec.schema)} ${readable(targetId ?? base)}`
            : readable(own)),
        ...(statement === undefined ? {} : { statement }),
        ...(typeof lifeValue === 'string' ? { lifecycle: lifeValue } : {}),
        phase: phaseOf(typeof lifeValue === 'string' ? lifeValue : undefined),
        ...(typeof rankValue === 'string' ? { rank: rankValue } : {}),
        values: d.values,
        refs: d.refs,
        links: [],
        gates: Object.keys(d.values).filter((f) => GATE_FIELD.test(f)),
        footprint: footprintOf(
          graph,
          d.refs.flatMap((r) => r.keys),
        ),
        ...(rec.loc === undefined || rec.loc === null ? {} : { loc: rec.loc }),
        record: rec,
      };
    });
    // Record links resolve within the pack, by id.
    const byId = new Map(rows.filter((r) => r.named).map((r) => [r.id, r.key]));
    drafts.forEach((d, i) => {
      const row = rows[i];
      if (row === undefined) return;
      row.links = d.linkIds.map(({ field, ids }) => ({
        field,
        rows: ids.map((rid) => byId.get(rid) ?? `?${rid}`),
      }));
    });
    for (const row of rows) rowIndex.set(row.key, row);
    const schemas = [...Map.groupBy(rows, (r) => r.schema)]
      .sort((a, b) => b[1].length - a[1].length)
      .map(([s]) => s);
    const group = groupOf(fields, rows.length, lifecycle);
    return {
      id,
      ordinal,
      schemas,
      rows,
      fields,
      ...(lifecycle === undefined ? {} : { lifecycle }),
      ...(rank === undefined ? {} : { rank }),
      ...(group === undefined ? {} : { group }),
      views: viewsOf(graph.views, id, rows),
    };
  });
  const all = list.flatMap((p) => p.rows);
  const byEntity = new Map<string, PackRow[]>();
  const byComponent = new Map<string, { row: PackRow; reach: Reach }[]>();
  for (const row of all) {
    for (const key of new Set(row.refs.flatMap((r) => r.keys))) {
      byEntity.set(key, [...(byEntity.get(key) ?? []), row]);
    }
    for (const [component, reach] of row.footprint) {
      byComponent.set(component, [...(byComponent.get(component) ?? []), { row, reach }]);
    }
  }
  const packs = new Map(list.map((p) => [p.id, p]));
  return {
    list,
    get: (id) => packs.get(id),
    row: (key) => rowIndex.get(key),
    rowsFor: (entity) => byEntity.get(entity) ?? [],
    rowsOn: (component) => byComponent.get(component) ?? [],
  };
}

const cache = new WeakMap<Graph, Packs>();

/** `packsOf`, once per graph. */
export function packsFor(graph: Graph): Packs {
  let packs = cache.get(graph);
  if (packs === undefined) {
    packs = packsOf(graph);
    cache.set(graph, packs);
  }
  return packs;
}

/** A row's value for `field` as the text a query and a cell compare. */
export function cellText(row: PackRow, field: string): string[] {
  switch (field) {
    case 'id':
      return [row.id];
    case 'title':
      return [row.title];
    case 'schema':
      return [row.schema];
    case 'pack':
      return [row.pack];
    case 'on':
      return [...row.footprint.keys()];
  }
  const v = row.values[field];
  if (v !== undefined) return Array.isArray(v) ? [...v] : [String(v)];
  const ref = row.refs.find((r) => r.field === field);
  if (ref !== undefined) return [...ref.keys];
  const link = row.links.find((l) => l.field === field);
  if (link !== undefined) return link.rows.map((k) => k.slice(k.indexOf(':') + 1));
  return [];
}

/** A record linked to an entity: naming it, or (for a component) something it owns. */
export interface Linked {
  row: PackRow;
  /** The owned entity the record names, when it is not the entity itself. */
  via?: string;
}

/**
 * The records an entity's page shows: those naming it, then for a component those naming what
 * it owns (its operations, states, configs), each with the entity it names.
 */
export function linkedTo(packs: Packs, graph: Graph, entity: string): Linked[] {
  const direct = packs.rowsFor(entity);
  const out: Linked[] = direct.map((row) => ({ row }));
  if (parseKey(entity)?.kind !== 'component') return out;
  const seen = new Set(direct.map((r) => r.key));
  for (const { row, reach } of packs.rowsOn(entity)) {
    if (reach !== 'inner' || seen.has(row.key)) continue;
    seen.add(row.key);
    const via = row.refs
      .flatMap((r) => r.keys)
      .find((k) => graph.outgoing(k, 'component').some((e) => keyOf(e.dst) === entity));
    out.push({ row, ...(via === undefined ? {} : { via }) });
  }
  return out;
}
