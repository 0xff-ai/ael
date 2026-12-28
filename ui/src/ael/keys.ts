import type { EntityKey, EntityKind } from './schema.generated';

export type { EntityKey, EntityKind };

/** The four facets, and `view` for a selection of their entities. */
export type Layer = 'intent' | 'architecture' | 'behavior' | 'reasoning' | 'view';

/**
 * The ontology's kinds grouped by layer (intent, architecture, behavior, reasoning), in the
 * schema's order. Spelled out rather than read from `EntityKind.options` so that code needing only
 * keys (the atlas, the front page's map) does not load zod and the generated schema; `keys.test.ts`
 * holds it to the schema.
 */
export const KIND_ORDER = [
  'requirement',
  'invariant',
  'component',
  'interface',
  'state',
  'operation',
  'flow',
  'decision',
  'tradeoff',
  'assumption',
  'slice',
] as const satisfies readonly EntityKind[];

const KIND_RANK = new Map<EntityKind, number>(KIND_ORDER.map((k, i) => [k, i]));

/** Kind order, then id: the order the graph lists entities in. */
export const byKey = (a: EntityKey, b: EntityKey): number =>
  (KIND_RANK.get(a.kind) ?? 0) - (KIND_RANK.get(b.kind) ?? 0) ||
  (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

export const LAYER_ORDER = [
  'intent',
  'architecture',
  'behavior',
  'reasoning',
  'view',
] as const satisfies readonly Layer[];

const LAYER: Record<EntityKind, Layer> = {
  requirement: 'intent',
  invariant: 'intent',
  component: 'architecture',
  interface: 'architecture',
  state: 'architecture',
  operation: 'behavior',
  flow: 'behavior',
  decision: 'reasoning',
  tradeoff: 'reasoning',
  assumption: 'reasoning',
  slice: 'view',
};

/** Canonical string form `<kind>.<id>`, the form maps keyed by entity use. */
export const keyOf = (k: EntityKey): string => `${k.kind}.${k.id}`;

const isEntityKind = (s: string): s is EntityKind => Object.hasOwn(LAYER, s);

/** Parses `<kind>.<id>`; the id may itself contain dots. Null for anything else. */
export const parseKey = (s: string): EntityKey | null => {
  const dot = s.indexOf('.');
  if (dot <= 0 || dot === s.length - 1) return null;
  const kind = s.slice(0, dot);
  return isEntityKind(kind) ? { kind, id: s.slice(dot + 1) } : null;
};

export const layerOf = (kind: EntityKind): Layer => LAYER[kind];

export const kindPlural = (kind: EntityKind): string =>
  `${kind.charAt(0).toUpperCase()}${kind.slice(1)}s`;
