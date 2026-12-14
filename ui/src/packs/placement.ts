// Pack records placed on the System Map: each record on the drawn nodes its references land on.
// An entity drawn at this level takes the record itself; one rolled up into a node (an operation
// into its component) marks the node and names itself as the node's member row; anything else
// lands where its footprint does.
import type { Graph } from '../ael/graph';
import { ownerOf, placesOf } from './footprint';
import type { PackRow } from './model';

export interface Placed {
  row: PackRow;
  /** The owned entity the record names inside the node (an operation, a state, a config). */
  member?: string;
}

/** Drawn node → the records on it, each once (with its member, when it names one). */
export function placeRows(
  graph: Graph,
  rows: readonly PackRow[],
  standsFor: ReadonlyMap<string, string>,
): Map<string, Placed[]> {
  const out = new Map<string, Map<string, Placed>>();
  const add = (node: string, placed: Placed) => {
    let on = out.get(node);
    if (on === undefined) {
      on = new Map();
      out.set(node, on);
    }
    const had = on.get(placed.row.key);
    if (had === undefined || (had.member === undefined && placed.member !== undefined)) {
      on.set(placed.row.key, placed);
    }
  };
  for (const row of rows) {
    for (const key of new Set(row.refs.flatMap((r) => r.keys))) {
      const node = standsFor.get(key);
      if (node !== undefined) {
        const member = node !== key && ownerOf(graph, key) !== undefined ? key : undefined;
        add(node, { row, ...(member === undefined ? {} : { member }) });
        continue;
      }
      for (const component of placesOf(graph, key).keys()) {
        const at = standsFor.get(component);
        if (at !== undefined) add(at, { row });
      }
    }
  }
  return new Map([...out].map(([node, on]) => [node, [...on.values()]]));
}

/** A node's member rows: the owned entities records name, in first-placed order. */
export function membersOf(placed: ReadonlyMap<string, readonly Placed[]>): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const [node, list] of placed) {
    const members = [...new Set(list.flatMap((p) => (p.member === undefined ? [] : [p.member])))];
    if (members.length > 0) out.set(node, members);
  }
  return out;
}

/** The drawn nodes any of `rows` lands on: a group's blast radius. */
export function blastRadius(
  placed: ReadonlyMap<string, readonly Placed[]>,
  rows: ReadonlySet<string>,
): Set<string> {
  const out = new Set<string>();
  for (const [node, list] of placed) if (list.some((p) => rows.has(p.row.key))) out.add(node);
  return out;
}
