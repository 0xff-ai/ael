// An entity's relations as the reading view shows them: every edge, grouped by direction and
// relation, each group named by a verb that reads from this entity's side.
import type { EntityKey } from '../ael/keys';
import { byKey, compareCodeUnits, keyOf } from '../ael/keys';
import { incomingLabel, outgoingLabel } from '../ael/labels';
import type { Edge, ShowEntityDetail } from '../ael/schema';

/** Group order: why first, then what the entity does, then what points at it. */
export const REL_ORDER: readonly string[] = [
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
  'triggered_by',
  'steps',
  'recovers',
  'transitions',
  'derived_from',
  'scope',
  'forbids',
  'forbids_per',
  'sanitizes',
  'via',
  'sides',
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
  return Array.from(byRel)
    .sort(([a], [b]) => relRank(a) - relRank(b) || compareCodeUnits(a, b))
    .map(([rel, list]) => {
      const other = list.map((e) => (dir === 'out' ? e.dst : e.src));
      const refs = Array.from(new Map(other.map((k) => [keyOf(k), k])).values()).sort(byKey);
      const verb = dir === 'in' ? incomingLabel(rel) : outgoingLabel(rel);
      return { id: `${dir}.${rel}`, dir, rel, verb, refs };
    });
}

/** Outgoing groups, then incoming; within each, why relations first. */
export const relationGroups = (detail: ShowEntityDetail): RelGroup[] => [
  ...groups('out', detail.outgoing ?? []),
  ...groups('in', detail.incoming ?? []),
];
