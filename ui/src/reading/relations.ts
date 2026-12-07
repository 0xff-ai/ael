// An entity's relations as the reading view shows them: every edge, grouped by direction and
// relation, each group named by a verb that reads from this entity's side.
import { byKey, type EntityKey, type EntityKind, keyOf } from '../ael/keys';
import type {
  AgentDiagnostic,
  CheckReport,
  CoreEdgeRel,
  Edge,
  ShowEntityDetail,
} from '../ael/schema';
import { relationPhrase } from '../document/references';

/** A relation read from its source's side: "BGSAVE reads Keyspace". Kinds may override. */
const ACTIVE: Record<CoreEdgeRel, string> = {
  bounds: 'bounds',
  scope: 'scopes',
  when: 'gated by',
  assumes: 'assumes',
  parent: 'part of',
  uses: 'uses',
  uses_part: 'uses part',
  forbids: 'forbids',
  forbids_per: 'forbids per',
  implements: 'implements',
  consumes: 'consumes',
  satisfies: 'satisfies',
  preserves: 'preserves',
  derived_from: 'derived from',
  transitions: 'transitions',
  component: 'owned by',
  interface: 'exposed on',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  sanitizes: 'sanitizes',
  trigger: 'triggered by',
  watches: 'watches',
  recovers: 'recovers',
  steps: 'steps through',
  motivated_by: 'motivated by',
  governs: 'governs',
  via: 'via',
  sides: 'weighs',
};

/** A component owns its states and configs; its operations run in it. */
const ACTIVE_BY_KIND: Partial<Record<EntityKind, Partial<Record<CoreEdgeRel, string>>>> = {
  operation: { component: 'runs in' },
};

const isCore = (rel: string): rel is CoreEdgeRel => Object.hasOwn(ACTIVE, rel);

/** The verb of a `kind` entity's outgoing relation (or body field of that name): "reads", "runs in". */
export const activeVerb = (rel: string, kind: EntityKind): string =>
  isCore(rel) ? (ACTIVE_BY_KIND[kind]?.[rel] ?? ACTIVE[rel]) : rel.replaceAll('_', ' ');

/** Relations that say why this entity is the way it is, keyed `<dir>.<rel>`. */
const WHY = new Set([
  'out.satisfies',
  'out.preserves',
  'out.assumes',
  'out.motivated_by',
  'in.governs',
]);

/** Group order: why first, then what the entity does, then what points at it. */
const REL_ORDER: readonly string[] = [
  'satisfies',
  'preserves',
  'motivated_by',
  'assumes',
  'governs',
  'reads',
  'writes',
  'calls',
  'uses',
  'uses_part',
  'implements',
  'consumes',
  'interface',
  'component',
  'parent',
  'when',
  'trigger',
  'steps',
  'watches',
  'recovers',
  'transitions',
  'derived_from',
  'scope',
  'bounds',
  'forbids',
  'forbids_per',
  'sanitizes',
  'via',
  'sides',
];

export interface RelGroup {
  /** `<dir>.<rel>`: the inspector target a chip opens (`rel=` in the URL). */
  id: string;
  dir: 'out' | 'in';
  rel: string;
  /** Read from this entity: "reads", "governed by". */
  verb: string;
  why: boolean;
  /** Distinct entities on the other end, in kind order then id. */
  refs: EntityKey[];
}

const relRank = (rel: string): number => {
  const i = REL_ORDER.indexOf(rel);
  return i === -1 ? REL_ORDER.length : i;
};

function groups(dir: 'out' | 'in', kind: EntityKind, edges: readonly Edge[]): RelGroup[] {
  const byRel = Map.groupBy(edges, (e) => e.rel);
  return [...byRel]
    .sort(([a], [b]) => relRank(a) - relRank(b) || (a < b ? -1 : a > b ? 1 : 0))
    .map(([rel, list]) => {
      const other = list.map((e) => (dir === 'out' ? e.dst : e.src));
      const refs = [...new Map(other.map((k) => [keyOf(k), k])).values()].sort(byKey);
      const verb = dir === 'in' ? relationPhrase(rel) : activeVerb(rel, kind);
      return { id: `${dir}.${rel}`, dir, rel, verb, why: WHY.has(`${dir}.${rel}`), refs };
    });
}

/** Outgoing groups, then incoming; within each, why relations first. */
export const relationGroups = (d: ShowEntityDetail): RelGroup[] => [
  ...groups('out', d.entity.key.kind, d.outgoing ?? []),
  ...groups('in', d.entity.key.kind, d.incoming ?? []),
];

/** The check's findings on one entity. */
export function findingsOf(check: CheckReport | undefined, key: string): AgentDiagnostic[] {
  if (check === undefined) return [];
  return check.diagnostics.filter((d) => d.entity !== null && keyOf(d.entity) === key);
}

/** "broken anchor" for `bind/broken-anchor`. */
export const ruleWords = (rule: string): string =>
  (rule.split('/')[1] ?? rule).replaceAll('-', ' ');
