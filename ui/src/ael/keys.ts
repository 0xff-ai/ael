import type { EntityKey, EntityKind } from './schema.generated';

export type { EntityKey, EntityKind };

export type Layer = 'intent' | 'architecture' | 'behavior' | 'reasoning';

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
] as const satisfies readonly EntityKind[];

const KIND_RANK = new Map<EntityKind, number>(KIND_ORDER.map((k, i) => [k, i]));

/** Orders two strings by UTF-16 code unit, the order `<` compares them in. */
export function compareCodeUnits(left: string, right: string): number {
  if (left < right) {
    return -1;
  }
  if (left > right) {
    return 1;
  }
  return 0;
}

/** Kind order, then id: the order the graph lists entities in. */
export const byKey = (a: EntityKey, b: EntityKey): number => {
  const kindOrder = (KIND_RANK.get(a.kind) ?? 0) - (KIND_RANK.get(b.kind) ?? 0);
  return kindOrder !== 0 ? kindOrder : compareCodeUnits(a.id, b.id);
};

export const LAYER_ORDER = [
  'intent',
  'architecture',
  'behavior',
  'reasoning',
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
};

/** Canonical string form `<kind>.<id>`, the form maps keyed by entity use. */
export const keyOf = (entityKey: EntityKey): string => `${entityKey.kind}.${entityKey.id}`;

const isEntityKind = (kindName: string): kindName is EntityKind => Object.hasOwn(LAYER, kindName);

/** Parses `<kind>.<id>`; the id may itself contain dots. Null for anything else. */
export const parseKey = (keyText: string): EntityKey | null => {
  const dot = keyText.indexOf('.');
  if (dot <= 0 || dot === keyText.length - 1) {
    return null;
  }
  const kind = keyText.slice(0, dot);
  return isEntityKind(kind) ? { kind, id: keyText.slice(dot + 1) } : null;
};

export const layerOf = (kind: EntityKind): Layer => LAYER[kind];

export const kindPlural = (kind: EntityKind): string =>
  `${kind.charAt(0).toUpperCase()}${kind.slice(1)}s`;
