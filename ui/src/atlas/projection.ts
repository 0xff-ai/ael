// What the atlas draws at one level, from the graph alone. The system level is the components
// and the interfaces between them, C4-style: a component with child components is one card
// (its parts counted, its uses and forbids rolled up) until it is opened, when its children are
// drawn inside it. By default every container opens while the whole system stays legible, else
// only a primary root holding most of it; the interfaces show while the drawing stays legible. A scoped level is one component's interior
// (its interfaces, operations and states) with stubs for whatever its edges reach
// outside it. Everything else (intent, reasoning, flows) sits on the cross-cutting rail, so
// every entity is drawn somewhere, rolled into a card, or stands on the rail.
//
// Every edge between drawn nodes is kept (a hover lights the boxes at their ends); `route` marks
// the resting skeleton the layout routes and draws: `uses` reduced transitively (a use another
// chain of uses already implies has no line, unless it crosses privilege levels), interfaces'
// edges, and never a forbids.

import { match, P } from 'ts-pattern';
import { bodyOf } from '../ael/body';
import type { Graph } from '../ael/graph';
import type { EntityKey, EntityKind } from '../ael/keys';
import { keyOf, parseKey } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';

type AtlasLevel = { kind: 'system' } | { kind: 'scope'; component: string };

export type AtlasRel =
  | 'uses'
  | 'forbids'
  | 'implements'
  /** `uses` whose target is an interface. */
  | 'uses_interface'
  | 'calls'
  | 'reads'
  | 'writes'
  | 'exposed_on';

export interface AtlasEdge {
  /** `src rel dst`, unique within a projection. */
  id: string;
  src: string;
  dst: string;
  rel: AtlasRel;
  /**
   * The endpoint drawn above the other, when the edge orders the ranks (a user above what it
   * uses, an interface above its implementer). Absent: it does not (forbids).
   */
  upper?: string;
  /** Laid out. The system level draws no other edge; a scope draws one while an end is lit. */
  route: boolean;
}

export interface AtlasNode {
  key: string;
  entity: EntityKey;
  /** Child components drawn inside this one, in graph order. */
  members: AtlasNode[];
  /** Outside the scoped component: drawn at the border, dashed. */
  stub: boolean;
  /** A component whose interior can be opened (it owns something to draw). */
  interior: boolean;
  /** Scoped level: the descendant component owning this node, when not the scoped one. */
  owner?: string;
  /** A closed container: how many components it holds, nested at any depth. */
  parts?: number;
  /** A closed container: the distinct drawn nodes it uses and forbids, its parts' rolled in. */
  rolled?: { uses: number; forbids: number };
  /** An open container: its members are drawn inside it. */
  open?: boolean;
}

/** What the system level draws: which containers are open, and whether interfaces show. */
export interface SystemView {
  open: ReadonlySet<string>;
  ports: boolean;
}

/** Rail groups in display order: the kinds no component contains. */
const RAIL_KINDS = [
  'invariant',
  'flow',
  'decision',
  'requirement',
  'tradeoff',
  'assumption',
] as const satisfies readonly EntityKind[];
type RailKind = (typeof RAIL_KINDS)[number];

interface RailGroup {
  kind: RailKind;
  keys: string[];
}

export interface Projection {
  level: AtlasLevel;
  /** Top-level nodes; containers hold their members. */
  nodes: AtlasNode[];
  edges: AtlasEdge[];
  rail: RailGroup[];
  /**
   * Every entity drawn at this level, or rolled up into a drawn node, mapped to that node's key
   * (an operation to its component at the system level). Rail entities map to themselves.
   */
  standsFor: ReadonlyMap<string, string>;
}

/** Every drawn node by key, containers and their members. */
export function nodesByKey(roots: readonly AtlasNode[]): Map<string, AtlasNode> {
  const out = new Map<string, AtlasNode>();
  const walk = (node: AtlasNode) => {
    out.set(node.key, node);
    node.members.forEach(walk);
  };
  roots.forEach(walk);
  return out;
}

const detailKey = (detail: ShowEntityDetail): string => keyOf(detail.entity.key);

/** The component owning an operation or state (`owner` edge), if any. */
function ownerOf(graph: Graph, key: string): string | undefined {
  const edge = graph.outgoing(key, 'owner')[0];
  return edge === undefined ? undefined : keyOf(edge.dst);
}

/** The component's parent, if it has one. */
const parentOf = (graph: Graph, key: string): string | undefined => {
  const edge = graph.outgoing(key, 'parent')[0];
  return edge === undefined ? undefined : keyOf(edge.dst);
};

/** `component` and every component nested under it, outermost first. */
function descendants(graph: Graph, component: string): string[] {
  const out = [component];
  for (let i = 0; i < out.length; i++) {
    const at = out[i];
    if (at === undefined) {
      break;
    }
    const key = parseKey(at);
    if (key === null) {
      continue;
    }
    for (const child of graph.children(key)) {
      const childKey = detailKey(child);
      if (!out.includes(childKey)) {
        out.push(childKey);
      }
    }
  }
  return out;
}

/** Interior kinds a scoped level draws, owned through `component` edges. */
const OWNED: ReadonlySet<EntityKind> = new Set(['operation', 'state']);

/** The entities a component's interior draws: what it and its descendants own or implement. */
export function interiorOf(graph: Graph, component: string): string[] {
  const inside = new Set(descendants(graph, component));
  const owned = graph.all
    .filter((detail) => OWNED.has(detail.entity.key.kind))
    .filter((detail) => {
      const owner = ownerOf(graph, detailKey(detail));
      return owner !== undefined && inside.has(owner);
    })
    .map(detailKey);
  const ports = [...inside].flatMap((componentKey) =>
    graph.outgoing(componentKey, 'implements').map((edge) => keyOf(edge.dst)),
  );
  const set = new Set([...owned, ...ports]);
  return graph.all.map(detailKey).filter((key) => set.has(key));
}

function railOf(graph: Graph): RailGroup[] {
  return RAIL_KINDS.map((kind) => ({ kind, keys: graph.byKind(kind).map(detailKey) })).filter(
    (group) => group.keys.length > 0,
  );
}

const edgeId = (src: string, rel: AtlasRel, dst: string) => `${src} ${rel} ${dst}`;

function pushEdge(out: Map<string, AtlasEdge>, edge: Omit<AtlasEdge, 'id' | 'route'>) {
  if (edge.src === edge.dst) {
    return;
  }
  const id = edgeId(edge.src, edge.rel, edge.dst);
  if (!out.has(id)) {
    out.set(id, { id, route: edge.rel !== 'forbids', ...edge });
  }
}

/** Whether `edge` joins two ends bound at different privilege levels. */
export function crossesPrivilege(graph: Graph, { src, dst }: AtlasEdge): boolean {
  const [from, to] = [src, dst].map((key) => graph.get(key)?.security_binding?.privilege);
  return from !== undefined && to !== undefined && from !== to;
}

/**
 * `uses` edges another chain of uses already implies leave the resting skeleton, except those of
 * `always`. One at a time,
 * in id order, so a cycle never drops both of two edges that imply each other: what each
 * source reaches over the skeleton stays what it reaches over every use.
 */
function reduceUses(edges: AtlasEdge[], always: (edge: AtlasEdge) => boolean): AtlasEdge[] {
  const kept = new Set(
    edges
      .filter((edge) => edge.rel === 'uses')
      .map((edge) => edge.id)
      .sort(),
  );
  const uses = edges.filter((edge) => edge.rel === 'uses');
  const next = Map.groupBy(uses, (edge) => edge.src);
  const reaches = (from: string, to: string, skip: string): boolean => {
    const seen = new Set([from]);
    const stack = (next.get(from) ?? [])
      .filter((edge) => edge.id !== skip && kept.has(edge.id))
      .map((edge) => edge.dst);
    for (let at = stack.pop(); at !== undefined; at = stack.pop()) {
      if (at === to) {
        return true;
      }
      if (seen.has(at)) {
        continue;
      }
      seen.add(at);
      for (const edge of next.get(at) ?? []) {
        if (kept.has(edge.id)) {
          stack.push(edge.dst);
        }
      }
    }
    return false;
  };
  for (const id of [...kept]) {
    const edge = uses.find((use) => use.id === id);
    if (edge !== undefined && !always(edge) && reaches(edge.src, edge.dst, id)) {
      kept.delete(id);
    }
  }
  return edges.map((edge) =>
    edge.rel === 'uses' && !kept.has(edge.id) ? { ...edge, route: false } : edge,
  );
}

/** Internal components: external dependencies have no parent and inflate the primary-root share. */
const isExternal = (detail: ShowEntityDetail): boolean => {
  const raw = detail.entity.body as ShowEntityDetail['entity']['body'] | undefined;
  if (raw === undefined) {
    return false;
  }
  const body = bodyOf(raw);
  return body.kind === 'component' && body.spec.external;
};

/** Components holding at least this share of internal components (and this many) open by default. */
const PRIMARY = { share: 0.4, least: 6 } as const;
/** Interfaces show by default while the drawing has at most this many nodes. */
const LEGIBLE_NODES = 30;

/** The containers in `graph`: components with child components. */
export const containersOf = (graph: Graph): string[] =>
  graph
    .byKind('component')
    .filter((detail) => graph.children(detail.entity.key).length > 0)
    .map(detailKey);

/** Every container while the whole system stays legible, else the roots that hold most of it. */
function openedByDefault(
  graph: Graph,
  containers: readonly string[],
  roots: ReturnType<typeof rootsOf>,
): Set<string> {
  if (countDrawn(graph, roots, new Set(containers)) <= LEGIBLE_NODES) {
    return new Set(containers);
  }
  const internal = graph.byKind('component').filter((detail) => !isExternal(detail)).length;
  const least = Math.max(PRIMARY.least, internal * PRIMARY.share);
  return new Set(
    roots
      .filter((detail) => graph.children(detail.entity.key).length > 0)
      .map(detailKey)
      .filter((root) => descendants(graph, root).length >= least),
  );
}

/**
 * The system level the URL asks for: `open` a key list, `all` or `none`. Absent: every container
 * opens while the whole system stays legible, else only a primary root holding most of it.
 * `ports` absent: interfaces show while the drawing stays legible.
 */
export function systemView(
  graph: Graph,
  open: string | undefined,
  ports: boolean | undefined,
): SystemView {
  const containers = containersOf(graph);
  const roots = rootsOf(graph);
  const opened = match(open)
    .with('all', () => new Set(containers))
    .with('none', () => new Set<string>())
    .with(P.string, (keys) => {
      const named = new Set(keys.split(','));
      return new Set(containers.filter((container) => named.has(container)));
    })
    .otherwise(() => openedByDefault(graph, containers, roots));
  const legible = () =>
    countDrawn(graph, roots, opened) + graph.byKind('interface').length <= LEGIBLE_NODES;
  return { open: opened, ports: ports ?? (open === 'all' || legible()) };
}

/**
 * The `open` search value for `opened`: absent when it is the default, `none` when empty, else
 * the keys in order.
 */
export function openParam(graph: Graph, opened: ReadonlySet<string>): string | undefined {
  const fallback = systemView(graph, undefined, false).open;
  const same = opened.size === fallback.size && opened.values().every((key) => fallback.has(key));
  if (same) {
    return undefined;
  }
  return opened.size === 0 ? 'none' : Array.from(opened).sort().join(',');
}

/** The `open` param with `container` opened, or closed, in what `opened` holds. */
export function toggleParam(
  graph: Graph,
  opened: ReadonlySet<string>,
  { container, open }: { container: string; open: boolean },
): string | undefined {
  const rest = [...opened].filter((key) => key !== container);
  return openParam(graph, new Set(open ? [...rest, container] : rest));
}

/** Components at the top level: those whose parent is missing from the graph, or none. */
function rootsOf(graph: Graph): ShowEntityDetail[] {
  const components = graph.byKind('component');
  const keys = new Set(components.map(detailKey));
  return components.filter((detail) => {
    const parent = parentOf(graph, detailKey(detail));
    return parent === undefined || !keys.has(parent);
  });
}

function countDrawn(
  graph: Graph,
  nodes: readonly ShowEntityDetail[],
  open: ReadonlySet<string>,
): number {
  return nodes.reduce(
    (count, detail) =>
      count +
      1 +
      (open.has(detailKey(detail))
        ? countDrawn(graph, graph.children(detail.entity.key), open)
        : 0),
    0,
  );
}

/** The drawn components that implement the interface `key`. */
const implementersOf = (
  graph: Graph,
  standsFor: ReadonlyMap<string, string>,
  key: string,
): Set<string> =>
  new Set(
    graph
      .incoming(key, 'implements')
      .map((edge) => standsFor.get(keyOf(edge.src)))
      .filter((host) => host !== undefined),
  );

function systemLevel(graph: Graph, view: SystemView): Projection {
  const components = graph.byKind('component');
  const componentKeys = new Set(components.map(detailKey));
  const node = (detail: ShowEntityDetail): AtlasNode => {
    const key = detailKey(detail);
    const children = graph.children(detail.entity.key);
    const open = children.length > 0 && view.open.has(key);
    return {
      key,
      entity: detail.entity.key,
      members: open ? children.map(node) : [],
      stub: false,
      interior: interiorOf(graph, key).length > 0,
      ...(open && { open: true }),
      ...(children.length > 0 && !open && { parts: descendants(graph, key).length - 1 }),
    };
  };
  const interfaces = graph.byKind('interface');
  const nodes = [...rootsOf(graph).map(node), ...(view.ports ? interfaces.map(node) : [])];

  const standsFor = new Map<string, string>();
  const drawn = (atlasNode: AtlasNode) => {
    standsFor.set(atlasNode.key, atlasNode.key);
    atlasNode.members.forEach(drawn);
    // A closed container stands for every component inside it.
    if (atlasNode.parts !== undefined) {
      for (const inner of descendants(graph, atlasNode.key).slice(1)) {
        standsFor.set(inner, atlasNode.key);
      }
    }
  };
  nodes.forEach(drawn);
  // Owned entities roll up to their component, or to the card it is closed into.
  for (const detail of graph.all) {
    if (!OWNED.has(detail.entity.key.kind)) {
      continue;
    }
    const owner = ownerOf(graph, detailKey(detail));
    const at = owner === undefined ? undefined : standsFor.get(owner);
    if (at !== undefined) {
      standsFor.set(detailKey(detail), at);
    }
  }
  // Interfaces left out stand as what implements them.
  if (!view.ports) {
    for (const detail of interfaces) {
      const impl = graph.incoming(detailKey(detail), 'implements')[0];
      const at = impl === undefined ? undefined : standsFor.get(keyOf(impl.src));
      if (at !== undefined) {
        standsFor.set(detailKey(detail), at);
      }
    }
  }
  const rail = railOf(graph);
  for (const railGroup of rail) {
    for (const key of railGroup.keys) {
      standsFor.set(key, key);
    }
  }

  // An edge between a container and what it holds is the nesting itself: not drawn.
  // Each container's descendants once, not once per edge end.
  const inside = new Map<string, ReadonlySet<string>>();
  const within = (outer: string): ReadonlySet<string> => {
    let set = inside.get(outer);
    if (set === undefined) {
      set = new Set(descendants(graph, outer).slice(1));
      inside.set(outer, set);
    }
    return set;
  };
  const holds = (outer: string, inner: string) =>
    standsFor.get(outer) === outer && within(outer).has(inner);
  const edges = new Map<string, AtlasEdge>();
  const roll = (key: string) => {
    const at = standsFor.get(key);
    return at !== undefined && (componentKeys.has(at) || view.ports) ? at : undefined;
  };
  const push = (edge: Omit<AtlasEdge, 'id' | 'route'>) => {
    if (holds(edge.src, edge.dst) || holds(edge.dst, edge.src)) {
      return;
    }
    pushEdge(edges, edge);
  };
  for (const detail of components) {
    const src = standsFor.get(detailKey(detail));
    if (src === undefined) {
      continue;
    }
    for (const edge of graph.outgoing(detailKey(detail), 'uses')) {
      if (edge.dst.kind === 'interface') {
        const hosts = implementersOf(graph, standsFor, keyOf(edge.dst));
        if (!view.ports) {
          // The use reaches what implements the interface left out.
          for (const host of hosts) {
            push({ src, dst: host, rel: 'uses', upper: src });
          }
        } else if (!hosts.has(src)) {
          // What implements an interface needs no second line for using it too.
          push({ src, dst: keyOf(edge.dst), rel: 'uses_interface', upper: src });
        }
        continue;
      }
      const dst = roll(keyOf(edge.dst));
      if (dst !== undefined) {
        push({ src, dst, rel: 'uses', upper: src });
      }
    }
    if (view.ports) {
      for (const edge of graph.outgoing(detailKey(detail), 'implements')) {
        const dst = keyOf(edge.dst);
        push({ src, dst, rel: 'implements', upper: dst });
      }
    }
    for (const edge of graph.outgoing(detailKey(detail), 'forbids')) {
      const dst = roll(keyOf(edge.dst));
      if (dst !== undefined) {
        push({ src, dst, rel: 'forbids' });
      }
    }
  }
  const known = (key: string) => standsFor.get(key) === key;
  const kept = reduceUses(
    [...edges.values()].filter((edge) => known(edge.src) && known(edge.dst)),
    // The trust overlay marks the lines that cross privilege levels, so each has one.
    (edge) => crossesPrivilege(graph, edge),
  );
  // A closed card wears what its parts use and forbid, counted once per drawn node.
  const rolledOf = (key: string) => ({
    uses: new Set(
      kept.filter((edge) => edge.src === key && edge.rel === 'uses').map((edge) => edge.dst),
    ).size,
    forbids: new Set(
      kept.filter((edge) => edge.src === key && edge.rel === 'forbids').map((edge) => edge.dst),
    ).size,
  });
  const withRolled = (atlasNode: AtlasNode): AtlasNode => ({
    ...atlasNode,
    members: atlasNode.members.map(withRolled),
    ...(atlasNode.parts !== undefined && { rolled: rolledOf(atlasNode.key) }),
  });
  return {
    level: { kind: 'system' },
    nodes: nodes.map(withRolled),
    edges: kept,
    rail,
    standsFor,
  };
}

/** Relations a scoped interior draws, from the operation's side. */
const OPERATION_RELS: readonly [string, AtlasRel][] = [
  ['calls', 'calls'],
  ['reads', 'reads'],
  ['writes', 'writes'],
  ['exposed_on', 'exposed_on'],
];

function scopedLevel(graph: Graph, component: string): Projection {
  const inside = new Set(descendants(graph, component));
  const interior = interiorOf(graph, component);
  const interiorSet = new Set(interior);
  const edges = new Map<string, AtlasEdge>();
  const stubs = new Set<string>();
  const reach = (key: string) => {
    if (!interiorSet.has(key) && graph.get(key) !== undefined) {
      stubs.add(key);
    }
  };
  for (const detail of graph.byKind('operation')) {
    const op = detailKey(detail);
    for (const [rel, as] of OPERATION_RELS) {
      for (const edge of graph.outgoing(op, rel)) {
        const dst = keyOf(edge.dst);
        if (!interiorSet.has(op) && !interiorSet.has(dst)) {
          continue;
        }
        reach(op);
        reach(dst);
        // Interfaces sit above what they expose; everything else hangs below its operation.
        pushEdge(edges, { src: op, dst, rel: as, upper: as === 'exposed_on' ? dst : op });
      }
    }
  }
  const node = (key: string, stub: boolean): AtlasNode | undefined => {
    const detail = graph.get(key);
    if (detail === undefined) {
      return undefined;
    }
    const owner = stub ? undefined : ownerOf(graph, key);
    return {
      key,
      entity: detail.entity.key,
      members: [],
      stub,
      interior: false,
      ...(owner !== undefined && owner !== component && inside.has(owner) && { owner }),
    };
  };
  const order = new Map(graph.all.map((detail, i) => [detailKey(detail), i]));
  const byGraph = (a: string, b: string) => (order.get(a) ?? 0) - (order.get(b) ?? 0);
  const nodes = [
    ...interior.map((key) => node(key, false)),
    ...Array.from(stubs)
      .sort(byGraph)
      .map((key) => node(key, true)),
  ].filter((atlasNode) => atlasNode !== undefined);

  const standsFor = new Map<string, string>();
  for (const atlasNode of nodes) {
    standsFor.set(atlasNode.key, atlasNode.key);
  }
  const rail = railOf(graph);
  for (const railGroup of rail) {
    for (const key of railGroup.keys) {
      standsFor.set(key, key);
    }
  }
  return {
    level: { kind: 'scope', component },
    nodes,
    edges: [...edges.values()],
    rail,
    standsFor,
  };
}

export function project(graph: Graph, level: AtlasLevel, view?: SystemView): Projection {
  return level.kind === 'system'
    ? systemLevel(graph, view ?? systemView(graph, undefined, undefined))
    : scopedLevel(graph, level.component);
}

/**
 * The level a `scope` search param asks for: a component with an interior to draw, else the
 * system.
 */
export function levelOf(graph: Graph, scope: string | undefined): AtlasLevel {
  if (scope === undefined) {
    return { kind: 'system' };
  }
  const detail = graph.get(scope);
  return detail?.entity.key.kind === 'component' && interiorOf(graph, scope).length > 0
    ? { kind: 'scope', component: scope }
    : { kind: 'system' };
}
