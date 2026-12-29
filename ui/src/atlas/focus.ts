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

/** The drawn node (or rail entry) each of `keys` stands as, deduplicated, in input order. */
function rollUp(p: Projection, keys: Iterable<string>): string[] {
  const out = new Set<string>();
  for (const key of keys) {
    const at = p.standsFor.get(key);
    if (at !== undefined) {
      out.add(at);
    }
  }
  return [...out];
}

/** What a flow's steps run, in order. Steps with only an action are skipped. */
export function flowSteps(graph: Graph, flow: string): string[] {
  const d = graph.get(flow);
  if (d === undefined) {
    return [];
  }
  const body = bodyOf(d.entity.body);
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

/** Graph neighbours of `key` over every relation, both directions. */
const neighbours = (graph: Graph, key: string): string[] => [
  ...graph.outgoing(key).map((e) => keyOf(e.dst)),
  ...graph.incoming(key).map((e) => keyOf(e.src)),
];

/**
 * What focusing `key` emphasises. A drawn node: itself, its drawn edges and their other ends,
 * and the rail entries related to it. A
 * flow: its steps in order and the drawn edges between consecutive ones. Anything else (an
 * invariant, a decision, an operation rolled into its component): itself and everything it is
 * related to (what it scopes, affects, preserves, or is preserved by), rolled up.
 */
export function highlightOf(graph: Graph, p: Projection, key: string): Highlight {
  const at = p.standsFor.get(key);
  if (at === undefined) {
    return NO_HIGHLIGHT;
  }
  const drawnHere = at === key && !isRail(p, key);
  if (drawnHere) {
    const edges = p.edges.filter((e) => e.src === key || e.dst === key);
    // The rail entries bearing on it: what scopes, affects or is preserved by it.
    const rail = rollUp(p, neighbours(graph, key)).filter((k) => isRail(p, k));
    return {
      keys: new Set([key, ...edges.flatMap((e) => [e.src, e.dst]), ...rail]),
      edges: new Set(edges.map((e) => e.id)),
      steps: new Map(),
    };
  }
  const steps = graph.get(key)?.entity.key.kind === 'flow' ? flowSteps(graph, key) : [];
  if (steps.length > 0) {
    const numbered = new Map<string, number[]>();
    steps.forEach((s, i) => {
      const node = p.standsFor.get(s);
      if (node === undefined) {
        return;
      }
      numbered.set(node, [...(numbered.get(node) ?? []), i + 1]);
    });
    const order = rollUp(p, steps);
    const pairs = new Set<string>();
    for (let i = 1; i < steps.length; i++) {
      const a = p.standsFor.get(steps[i - 1] ?? '');
      const b = p.standsFor.get(steps[i] ?? '');
      if (a !== undefined && b !== undefined && a !== b) {
        pairs.add(`${a}\n${b}`);
      }
    }
    const edges = p.edges.filter(
      (e) => pairs.has(`${e.src}\n${e.dst}`) || pairs.has(`${e.dst}\n${e.src}`),
    );
    return {
      keys: new Set([at, ...order]),
      edges: new Set(edges.map((e) => e.id)),
      steps: numbered,
    };
  }
  return {
    keys: new Set([at, ...rollUp(p, neighbours(graph, key))]),
    edges: new Set(),
    steps: new Map(),
  };
}

const isRail = (p: Projection, key: string): boolean => p.rail.some((g) => g.keys.includes(key));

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

export function spotlightOf(p: Projection, root: string, sets: SpotEnvelopes): Spotlight {
  const classes = new Map<string, SpotClass>();
  const essential = new Set(rollUp(p, sets.essential));
  // Write weaker highlights first so the strongest wins when entities share a node.
  for (const key of rollUp(p, sets.full)) {
    classes.set(key, sets.scope === 'full' ? 'kept' : 'related');
  }
  for (const key of essential) {
    classes.set(key, 'kept');
  }
  const at = p.standsFor.get(root);
  if (at !== undefined) {
    classes.set(at, 'root');
  }
  return { root, classes, essential };
}

/** A drawn node's or rail entry's class: anything the envelope never reached is `out`. */
export const spotClass = (s: Spotlight, key: string): SpotClass => s.classes.get(key) ?? 'out';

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
export function rollMarks(p: Projection, data: MarkData): ReadonlyMap<string, NodeMarks> {
  const out = new Map<string, NodeMarks>();
  const at = (key: string): NodeMarks | undefined => {
    const node = p.standsFor.get(key);
    if (node === undefined) {
      return undefined;
    }
    let m = out.get(node);
    if (m === undefined) {
      m = { findings: 0, pinned: false };
      out.set(node, m);
    }
    return m;
  };
  for (const [key, n] of data.health ?? []) {
    const m = at(key);
    if (m !== undefined) {
      m.findings += n;
    }
  }
  for (const [key, change] of data.diff ?? []) {
    const m = at(key);
    if (m === undefined) {
      continue;
    }
    const own = p.standsFor.get(key) === key;
    if (own) {
      m.diff = change;
    } else {
      m.diff ??= 'amended';
    }
  }
  for (const key of data.pinned?.keys() ?? []) {
    const m = at(key);
    if (m !== undefined) {
      m.pinned = true;
    }
  }
  for (const [key, m] of out) {
    if (m.findings === 0 && m.diff === undefined && !m.pinned) {
      out.delete(key);
    }
  }
  return out;
}

/** A node's or rail entry's marks, as words for its accessible name. */
export function markWords(m: NodeMarks | undefined): string[] {
  if (m === undefined) {
    return [];
  }
  const out: string[] = [];
  if (m.findings > 0) {
    out.push(m.findings === 1 ? '1 finding' : `${m.findings} findings`);
  }
  if (m.diff !== undefined) {
    out.push(m.diff);
  }
  if (m.pinned) {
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
  return edges.filter((e) => {
    const overlay = OVERLAY_OF[e.rel];
    return overlay === undefined || overlays.has(overlay);
  });
}

// ---------------------------------------------------------------- trust

export type TrustMark = 'privileged' | 'untrusted' | 'secret';

/** What an entity's security binding says, as glyphs: privileged, untrusted (or tainted), secret. */
export function trustOf(graph: Graph, key: string): TrustMark[] {
  const b = graph.get(key)?.security_binding;
  if (b === undefined) {
    return [];
  }
  const out: TrustMark[] = [];
  if (b.privilege === 'privileged') {
    out.push('privileged');
  }
  if (b.privilege === 'untrusted' || b.integrity === 'untrusted') {
    out.push('untrusted');
  }
  if (b.confidentiality === 'secret') {
    out.push('secret');
  }
  return out;
}

/** Whether any entity carries a security binding: the Trust overlay is offered only then. */
export const hasTrust = (graph: Graph): boolean =>
  graph.all.some((d) => d.security_binding !== undefined);

/** Drawn edges joining two ends bound at different privilege levels: trust boundary crossings. */
export function trustCrossings(graph: Graph, edges: readonly AtlasEdge[]): Set<string> {
  const privilege = (key: string) => graph.get(key)?.security_binding?.privilege;
  return new Set(
    edges
      .filter((e) => {
        const a = privilege(e.src);
        const b = privilege(e.dst);
        return a !== undefined && b !== undefined && a !== b;
      })
      .map((e) => e.id),
  );
}
