// Where a record lands in the system: the components its references reach. Whatever a pack calls
// its reference fields (`target`, `targets`, `sanitizes`, `scope`), every entity it names is placed
// through the graph's own edges, so any pack's records get a footprint and a place on the map.
import type { Graph } from '../ael/graph';
import { keyOf, parseKey } from '../ael/keys';
import { AXIS_MAX } from './conventions';

/**
 * How a record reaches a component: it names the component (`direct`), something the component
 * owns (`inner`), or something that bears on it through another edge (`soft`).
 */
export type Reach = 'direct' | 'inner' | 'soft';

export type Footprint = ReadonlyMap<string, Reach>;

const STRENGTH: Record<Reach, number> = { direct: 3, inner: 2, soft: 1 };

/** The stronger of two reaches. */
export const stronger = (a: Reach | undefined, b: Reach): Reach =>
  a === undefined || STRENGTH[b] > STRENGTH[a] ? b : a;

/** Relations that say why, not where: they place nothing. */
const UNPLACED = new Set(['motivated_by', 'derived_from', 'assumes', 'when']);

/** The component owning `key` (an operation, state, config), if any. */
export function ownerOf(graph: Graph, key: string): string | undefined {
  const edge = graph.outgoing(key, 'component')[0];
  return edge === undefined ? undefined : keyOf(edge.dst);
}

/** The components `key` places on, and how. */
export function placesOf(graph: Graph, key: string): Map<string, Reach> {
  const out = new Map<string, Reach>();
  const kind = parseKey(key)?.kind;
  if (kind === undefined || graph.get(key) === undefined) return out;
  if (kind === 'component') return out.set(key, 'direct');
  const owner = ownerOf(graph, key);
  if (owner !== undefined) return out.set(owner, 'inner');
  if (kind === 'interface') {
    for (const e of graph.incoming(key, 'implements')) out.set(keyOf(e.src), 'soft');
    if (out.size > 0) return out;
  }
  // Anything else bears on what its edges reach, one hop out.
  for (const e of graph.outgoing(key)) {
    if (UNPLACED.has(e.rel)) continue;
    const dst = keyOf(e.dst);
    const at = e.dst.kind === 'component' ? dst : ownerOf(graph, dst);
    if (at !== undefined) out.set(at, 'soft');
  }
  return out;
}

/** The footprint of a record naming `keys`. */
export function footprintOf(graph: Graph, keys: readonly string[]): Footprint {
  const out = new Map<string, Reach>();
  for (const key of keys) {
    for (const [component, reach] of placesOf(graph, key)) {
      out.set(component, stronger(out.get(component), reach));
    }
  }
  return out;
}

/**
 * The footprint stripe's columns: the components any of `footprints` reaches, in graph order.
 * Past `max`, nested components give way to their parents until it fits (or nothing nests).
 */
export function footprintAxis(
  graph: Graph,
  footprints: Iterable<Footprint>,
  max = AXIS_MAX,
): string[] {
  const order = new Map(graph.byKind('component').map((d, i) => [keyOf(d.entity.key), i]));
  let axis = new Set<string>();
  for (const fp of footprints) for (const c of fp.keys()) axis.add(c);
  while (axis.size > max) {
    const up = new Set([...axis].map((c) => parentOf(graph, c) ?? c));
    if (up.size === axis.size && [...up].every((c) => axis.has(c))) break;
    axis = up;
  }
  return [...axis].sort((a, b) => (order.get(a) ?? 0) - (order.get(b) ?? 0));
}

const parentOf = (graph: Graph, component: string): string | undefined => {
  const up = graph.outgoing(component, 'parent')[0];
  return up === undefined ? undefined : keyOf(up.dst);
};

/** Where `component` shows on `axis`: itself, else its nearest ancestor there. */
export function onAxis(
  graph: Graph,
  axis: ReadonlySet<string>,
  component: string,
): string | undefined {
  let at: string | undefined = component;
  for (let i = 0; i < 32 && at !== undefined; i++) {
    if (axis.has(at)) return at;
    at = parentOf(graph, at);
  }
  return undefined;
}

/** A footprint read on `axis`: a nested component's reach shows on its ancestor as `inner`. */
export function footprintOnAxis(
  graph: Graph,
  axis: ReadonlySet<string>,
  footprint: Footprint,
): Map<string, Reach> {
  const out = new Map<string, Reach>();
  for (const [component, reach] of footprint) {
    const at = onAxis(graph, axis, component);
    if (at === undefined) continue;
    const shown = at === component || reach === 'soft' ? reach : 'inner';
    out.set(at, stronger(out.get(at), shown));
  }
  return out;
}
