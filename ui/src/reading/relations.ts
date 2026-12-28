// An entity's relations as the reading view shows them: every edge, grouped by direction and
// relation, each group named by a verb that reads from this entity's side.
import { byKey, type EntityKey, keyOf } from '../ael/keys';
import type { CoreEdgeRel, Edge, ShowEntityDetail } from '../ael/schema';
import { relationPhrase } from '../document/references';

/** A relation read from its source's side: "BGSAVE reads Keyspace". */
const ACTIVE: Record<CoreEdgeRel, string> = {
  scope: 'scopes',
  assumes: 'assumes',
  parent: 'part of',
  uses: 'uses',
  forbids: 'forbids',
  forbids_per: 'forbids per',
  implements: 'implements',
  satisfies: 'satisfies',
  preserves: 'preserves',
  derived_from: 'derived from',
  transitions: 'transitions',
  owner: 'owned by',
  exposed_on: 'exposed on',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  sanitizes: 'sanitizes',
  trigger: 'triggered by',
  watches: 'watches',
  recovers: 'recovers',
  steps: 'steps through',
  motivated_by: 'motivated by',
  affects: 'affects',
  via: 'via',
  sides: 'weighs',
  members: 'groups',
};

const isCore = (rel: string): rel is CoreEdgeRel => Object.hasOwn(ACTIVE, rel);

/** The verb of an outgoing relation (or body field of that name): "reads", "owned by". */
export const activeVerb = (rel: string): string =>
  isCore(rel) ? ACTIVE[rel] : rel.replaceAll('_', ' ');

/** Group order: why first, then what the entity does, then what points at it. */
const REL_ORDER: readonly string[] = [
  'satisfies',
  'preserves',
  'motivated_by',
  'assumes',
  'affects',
  'reads',
  'writes',
  'calls',
  'uses',
  'implements',
  'exposed_on',
  'owner',
  'parent',
  'trigger',
  'steps',
  'watches',
  'recovers',
  'transitions',
  'derived_from',
  'scope',
  'forbids',
  'forbids_per',
  'sanitizes',
  'via',
  'sides',
  'members',
];

export interface RelGroup {
  /** `<dir>.<rel>`. */
  id: string;
  dir: 'out' | 'in';
  rel: string;
  /** Read from this entity: "reads", "affected by". */
  verb: string;
  /** Distinct entities on the other end, in kind order then id. */
  refs: EntityKey[];
}

const relRank = (rel: string): number => {
  const i = REL_ORDER.indexOf(rel);
  return i === -1 ? REL_ORDER.length : i;
};

function groups(dir: 'out' | 'in', edges: readonly Edge[]): RelGroup[] {
  const byRel = Map.groupBy(edges, (e) => e.rel);
  return [...byRel]
    .sort(([a], [b]) => relRank(a) - relRank(b) || (a < b ? -1 : a > b ? 1 : 0))
    .map(([rel, list]) => {
      const other = list.map((e) => (dir === 'out' ? e.dst : e.src));
      const refs = [...new Map(other.map((k) => [keyOf(k), k])).values()].sort(byKey);
      const verb = dir === 'in' ? relationPhrase(rel) : activeVerb(rel);
      return { id: `${dir}.${rel}`, dir, rel, verb, refs };
    });
}

/** Outgoing groups, then incoming; within each, why relations first. */
export const relationGroups = (d: ShowEntityDetail): RelGroup[] => [
  ...groups('out', d.outgoing ?? []),
  ...groups('in', d.incoming ?? []),
];

/** "broken anchor" for `bind/broken-anchor`. */
export const ruleWords = (rule: string): string =>
  (rule.split('/')[1] ?? rule).replaceAll('-', ' ');
