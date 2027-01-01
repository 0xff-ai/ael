// What the atlas emphasises on top of a fixed drawing: the entity in focus and what it touches,
// a flow's steps in order, the Agent Spotlight's scope classes, marks rolled up onto drawn
// nodes, and which edges the overlays show. Pure, and none of it feeds the layout, so turning
// any of it on or off never moves a node.

import { bodyOf } from '../ael/body';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { DiffMark, MarkData } from '../ael/marks';
import type { ContextScope } from '../ael/schema';
import type { Overlay } from '../ael/search';
import type { AtlasEdge, AtlasRel, Projection } from './projection';
import { crossesPrivilege } from './projection';

/** The drawn node (or rail entry) each of `keys` stands as, deduplicated, in input order. */
function rollUp(projection: Projection, keys: Iterable<string>): string[] {
  const out = new Set<string>();
  for (const key of keys) {
    const at = projection.standsFor.get(key);
    if (at !== undefined) {
      out.add(at);
    }
  }
  return [...out];
}

/** What a flow's steps run, in order. Steps with only an action are skipped. */
export function flowSteps(graph: Graph, flow: string): string[] {
  const detail = graph.get(flow);
  if (detail === undefined) {
    return [];
  }
  const body = bodyOf(detail.entity.body);
  if (body.kind !== 'flow') {
    return [];
  }
  const steps: string[] = [];
  for (const { run } of body.spec.steps ?? []) {
    if (run !== undefined) {
      steps.push(keyOf(run));
    }
  }
  return steps;
}

export interface Highlight {
  /** Drawn nodes and rail entries to emphasise. */
  keys: ReadonlySet<string>;
  /** Drawn edges to emphasise. */
  edges: ReadonlySet<string>;
  /** A flow's step numbers (1-based) on the node each step stands as. */
  steps: ReadonlyMap<string, readonly number[]>;
}

export const NO_HIGHLIGHT: Highlight = { keys: new Set(), edges: new Set(), steps: new Map() };

/** How a card reads when a lit `forbids` edge ends at it. */
export type ForbidRole = 'forbidden' | 'partial';

/** What a highlight does to the drawn nodes. */
export interface NodeFocus {
  litKeys: ReadonlySet<string>;
  forbids: ReadonlyMap<string, ForbidRole>;
}

/**
 * The nodes `highlight` keeps lit and the ones it marks forbidden. With an `anchor` (the hovered or
 * selected node), only the ends of the anchor's own `forbids` edges are lit and marked. If the
 * anchor uses a container and forbids a collapsed child inside it, the container is `partial`: it
 * stays a normal used card instead of contradicting its arrow.
 */
export function nodeFocus(
  edges: readonly AtlasEdge[],
  { keys, edges: litEdges }: Highlight,
  anchor: string | undefined,
): NodeFocus {
  if (keys.size === 0) {
    return { litKeys: keys, forbids: new Map() };
  }
  const lit = edges.filter((edge) => litEdges.has(edge.id));
  const forbidden = lit.filter((edge) => edge.rel === 'forbids');
  if (anchor === undefined) {
    return { litKeys: keys, forbids: new Map(forbidden.map((edge) => [edge.dst, 'forbidden'])) };
  }
  const allowed = lit.filter((edge) => edge.rel !== 'forbids');
  const used = new Set(allowed.filter((edge) => edge.src === anchor).map((edge) => edge.dst));
  const ownForbids = forbidden.filter((edge) => edge.src === anchor).map((edge) => edge.dst);
  return {
    litKeys: new Set([anchor, ...allowed.flatMap((edge) => [edge.src, edge.dst]), ...ownForbids]),
    forbids: new Map(ownForbids.map((key) => [key, used.has(key) ? 'partial' : 'forbidden'])),
  };
}

/** Graph neighbours of `key` over every relation, both directions. */
const neighbours = (graph: Graph, key: string): string[] => [
  ...graph.outgoing(key).map((e) => keyOf(e.dst)),
  ...graph.incoming(key).map((e) => keyOf(e.src)),
];

/**
 * What focusing `key` emphasises. A drawn node: itself, its drawn edges and their other ends,
 * and the rail entries related to it. A
 * flow: its steps in order and the drawn edges between consecutive ones. A component closed into a
 * container's card: that card, and the card's edges that carry the component's own relations.
 * Anything else (an invariant, a decision, an operation rolled into its component): itself and
 * everything it is related to (what it scopes, affects, preserves, or is preserved by), rolled up.
 */
export function highlightOf(graph: Graph, projection: Projection, key: string): Highlight {
  const at = projection.standsFor.get(key);
  if (at === undefined) {
    return NO_HIGHLIGHT;
  }
  const drawnHere = at === key && !isRail(projection, key);
  if (drawnHere) {
    const edges = projection.edges.filter((e) => e.src === key || e.dst === key);
    // The rail entries bearing on it: what scopes, affects or is preserved by it.
    const rail = rollUp(projection, neighbours(graph, key)).filter((k) => isRail(projection, k));
    return {
      keys: new Set([key, ...edges.flatMap((e) => [e.src, e.dst]), ...rail]),
      edges: new Set(edges.map((e) => e.id)),
      steps: new Map(),
    };
  }
  const kind = graph.get(key)?.entity.key.kind;
  if (kind === 'component') {
    const edges = carriedEdges(graph, projection, { key, at });
    return {
      keys: new Set([at, ...edges.flatMap((edge) => [edge.src, edge.dst])]),
      edges: new Set(edges.map((edge) => edge.id)),
      steps: new Map(),
    };
  }
  const steps = kind === 'flow' ? flowSteps(graph, key) : [];
  if (steps.length > 0) {
    const numbered = new Map<string, number[]>();
    steps.forEach((stepKey, i) => {
      const node = projection.standsFor.get(stepKey);
      if (node === undefined) {
        return;
      }
      numbered.set(node, [...(numbered.get(node) ?? []), i + 1]);
    });
    const order = rollUp(projection, steps);
    const pairs = new Set<string>();
    for (let i = 1; i < steps.length; i++) {
      const fromNode = projection.standsFor.get(steps[i - 1] ?? '');
      const toNode = projection.standsFor.get(steps[i] ?? '');
      if (fromNode !== undefined && toNode !== undefined && fromNode !== toNode) {
        pairs.add(`${fromNode}\n${toNode}`);
      }
    }
    const edges = projection.edges.filter(
      (e) => pairs.has(`${e.src}\n${e.dst}`) || pairs.has(`${e.dst}\n${e.src}`),
    );
    return {
      keys: new Set([at, ...order]),
      edges: new Set(edges.map((e) => e.id)),
      steps: numbered,
    };
  }
  return {
    keys: new Set([at, ...rollUp(projection, neighbours(graph, key))]),
    edges: new Set(),
    steps: new Map(),
  };
}

/** The edges of the card `at` that carry a relation of the component `key`, which is closed into it. */
function carriedEdges(
  graph: Graph,
  projection: Projection,
  { key, at }: { key: string; at: string },
): AtlasEdge[] {
  const ends = (rel: string) =>
    new Set(
      rollUp(
        projection,
        graph.outgoing(key, rel).map((edge) => keyOf(edge.dst)),
      ),
    );
  const uses = ends('uses');
  const outgoing: Partial<Record<AtlasRel, ReadonlySet<string>>> = {
    uses,
    uses_interface: uses,
    implements: ends('implements'),
    forbids: ends('forbids'),
  };
  const users = new Set(
    rollUp(
      projection,
      graph.incoming(key, 'uses').map((edge) => keyOf(edge.src)),
    ),
  );
  return projection.edges.filter(
    ({ src, dst, rel }) =>
      (src === at && outgoing[rel]?.has(dst) === true) ||
      (dst === at && rel === 'uses' && users.has(src)),
  );
}

const isRail = (projection: Projection, key: string): boolean =>
  projection.rail.some((g) => g.keys.includes(key));

// ---------------------------------------------------------------- spotlight

export type SpotClass = 'root' | 'kept' | 'related' | 'out';

interface SpotEnvelopes {
  full: readonly string[];
  essential: readonly string[];
  scope: ContextScope;
}

export interface Spotlight {
  root: string;
  /** Per drawn node or rail entry: the strongest class of anything standing as it. */
  classes: ReadonlyMap<string, SpotClass>;
  essential: ReadonlySet<string>;
}

export function spotlightOf(projection: Projection, root: string, sets: SpotEnvelopes): Spotlight {
  const classes = new Map<string, SpotClass>();
  const essential = new Set(rollUp(projection, sets.essential));
  // Write weaker highlights first so the strongest wins when entities share a node.
  for (const key of rollUp(projection, sets.full)) {
    classes.set(key, sets.scope === 'full' ? 'kept' : 'related');
  }
  for (const key of essential) {
    classes.set(key, 'kept');
  }
  const at = projection.standsFor.get(root);
  if (at !== undefined) {
    classes.set(at, 'root');
  }
  return { root, classes, essential };
}

/** A drawn node's or rail entry's class: anything the envelope never reached is `out`. */
export const spotClass = (spotlight: Spotlight, key: string): SpotClass =>
  spotlight.classes.get(key) ?? 'out';

// ---------------------------------------------------------------- marks

export interface NodeMarks {
  findings: number;
  diff?: DiffMark;
  pinned: boolean;
}

/**
 * Marks rolled up onto drawn nodes: a component carries its operations' and states'
 * findings and pins, and shows a change when anything in it changed (its own change, else
 * `amended`).
 */
export function rollMarks(projection: Projection, data: MarkData): ReadonlyMap<string, NodeMarks> {
  const out = new Map<string, NodeMarks>();
  const at = (key: string): NodeMarks | undefined => {
    const node = projection.standsFor.get(key);
    if (node === undefined) {
      return undefined;
    }
    let nodeMarks = out.get(node);
    if (nodeMarks === undefined) {
      nodeMarks = { findings: 0, pinned: false };
      out.set(node, nodeMarks);
    }
    return nodeMarks;
  };
  for (const [key, findingCount] of data.health ?? []) {
    const nodeMarks = at(key);
    if (nodeMarks !== undefined) {
      nodeMarks.findings += findingCount;
    }
  }
  for (const [key, change] of data.diff ?? []) {
    const nodeMarks = at(key);
    if (nodeMarks === undefined) {
      continue;
    }
    const own = projection.standsFor.get(key) === key;
    if (own) {
      nodeMarks.diff = change;
    } else {
      nodeMarks.diff ??= 'amended';
    }
  }
  for (const key of data.pinned?.keys() ?? []) {
    const nodeMarks = at(key);
    if (nodeMarks !== undefined) {
      nodeMarks.pinned = true;
    }
  }
  for (const [key, nodeMarks] of out) {
    if (nodeMarks.findings === 0 && nodeMarks.diff === undefined && !nodeMarks.pinned) {
      out.delete(key);
    }
  }
  return out;
}

/** A node's or rail entry's marks, as words for its accessible name. */
export function markWords(nodeMarks: NodeMarks | undefined): string[] {
  if (nodeMarks === undefined) {
    return [];
  }
  const out: string[] = [];
  if (nodeMarks.findings > 0) {
    out.push(nodeMarks.findings === 1 ? '1 finding' : `${nodeMarks.findings} findings`);
  }
  if (nodeMarks.diff !== undefined) {
    out.push(nodeMarks.diff);
  }
  if (nodeMarks.pinned) {
    out.push('pinned');
  }
  return out;
}

// ---------------------------------------------------------------- overlays

/** The overlay that shows each relation at rest; relations with none are always drawn. */
const OVERLAY_OF: Partial<Record<AtlasRel, Overlay>> = {
  forbids: 'boundaries',
};

/**
 * The edges drawn at rest under `overlays`: forbids only with the boundaries overlay. A lit
 * node's edges show whatever the overlays say.
 */
export function visibleEdges(
  edges: readonly AtlasEdge[],
  overlays: ReadonlySet<Overlay>,
): AtlasEdge[] {
  return edges.filter((edge) => {
    const overlay = OVERLAY_OF[edge.rel];
    return overlay === undefined || overlays.has(overlay);
  });
}

// ---------------------------------------------------------------- trust

export type TrustMark = 'privileged' | 'untrusted' | 'secret';

/** What an entity's security binding says, as glyphs: privileged, untrusted (or tainted), secret. */
export function trustOf(graph: Graph, key: string): TrustMark[] {
  const binding = graph.get(key)?.security_binding;
  if (binding === undefined) {
    return [];
  }
  const out: TrustMark[] = [];
  if (binding.privilege === 'privileged') {
    out.push('privileged');
  }
  if (binding.privilege === 'untrusted' || binding.integrity === 'untrusted') {
    out.push('untrusted');
  }
  if (binding.confidentiality === 'secret') {
    out.push('secret');
  }
  return out;
}

/** Whether any entity carries a security binding: the Trust overlay is offered only then. */
export const hasTrust = (graph: Graph): boolean =>
  graph.all.some((d) => d.security_binding !== undefined);

/** Drawn edges joining two ends bound at different privilege levels: trust boundary crossings. */
export function trustCrossings(graph: Graph, edges: readonly AtlasEdge[]): Set<string> {
  return new Set(edges.filter((edge) => crossesPrivilege(graph, edge)).map((edge) => edge.id));
}
