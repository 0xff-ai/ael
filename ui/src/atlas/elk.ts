// The Eclipse Layout Kernel's layered algorithm (elkjs), downward: nested boxes laid out in one
// pass (a container's members inside it, lines that cross its border routed with the rest), with
// orthogonal lines. ELK is loaded on first use, so only the System Map pays for it. Pure in effect:
// the same input gives the same output.
import type { ElkNode } from 'elkjs/lib/elk-api';
import type { Box, Point } from '../diagrams/geometry';

/** A box to lay out. */
export interface LayoutBox {
  key: string;
  w: number;
  h: number;
  /** Members drawn inside (an open container); `w` is then its least width, `h` its title's height. */
  members: LayoutBox[];
}

/** A line to route, from `src` down to `dst`. */
export interface LayoutLink {
  id: string;
  src: string;
  dst: string;
}

export interface PlacedNode {
  key: string;
  /** A card, or an open container's frame. */
  box: Box;
  /** An open container: its title and controls, across its frame's top edge. */
  label?: Box;
  /** The container this node is drawn inside, if any. */
  parent?: string;
  /** Outside the scoped component: a stub, drawn outside its frame. */
  side: boolean;
}

interface RoutedEdge {
  id: string;
  /** From the `src` end to the `dst` end; consecutive points share x or y. */
  points: Point[];
}

export interface AtlasGeometry {
  width: number;
  height: number;
  /** Every node, containers before their members. */
  nodes: PlacedNode[];
  edges: RoutedEdge[];
  /** Around a scoped level's interior, its stubs outside it. */
  frame?: Box;
}

/** ELK layout options by their full names. */
export type ElkOptions = Readonly<Record<string, string>>;

interface Engine {
  layout: (graph: ElkNode) => Promise<ElkNode>;
}
let engine: Promise<Engine> | undefined;
/**
 * ELK in this thread, for tests only: a page lays out on a worker, so the bundled build (1.5 MB,
 * uncompressed inline in every chunk that reaches it) never ships to a browser.
 */
const inlineElk = (): Promise<Engine> =>
  import.meta.env.MODE === 'test'
    ? import('elkjs/lib/elk.bundled.js').then((m) => new m.default())
    : Promise.reject(new Error('The System map lays out on a Worker: this browser has none'));
/**
 * ELK, imported on first use. In a browser it lays out on a worker thread, so a large map's
 * layout never blocks a click or a frame; without workers (tests) it runs in place.
 */
const elk = (): Promise<Engine> => {
  engine ??=
    typeof Worker === 'undefined'
      ? inlineElk()
      : Promise.all([
          import('elkjs/lib/elk-api.js'),
          import('elkjs/lib/elk-worker.min.js?url'),
        ]).then(
          ([api, worker]) =>
            new api.default({ algorithms: ['layered'], workerUrl: worker.default }),
        );
  return engine;
};

/**
 * Starts loading ELK without laying anything out, so the download runs while the map's data is
 * still on its way. Only where a worker will run it: tests load ELK when they lay out.
 */
export function warmElk(): void {
  if (typeof Worker === 'undefined') {
    return;
  }
  // A failure stays cached in `engine`, and the first layout reports it.
  elk().catch(() => undefined);
}

const BASE: ElkOptions = {
  'elk.algorithm': 'layered',
  'elk.direction': 'DOWN',
  'elk.edgeRouting': 'ORTHOGONAL',
  'elk.hierarchyHandling': 'INCLUDE_CHILDREN',
  'elk.json.shapeCoords': 'ROOT',
  'elk.json.edgeCoords': 'ROOT',
};

/** What ELK placed, in the drawing's coordinates. */
export interface ElkLayout {
  width: number;
  height: number;
  boxes: ReadonlyMap<string, Box>;
  /** By link id, from `src` to `dst`. */
  lines: ReadonlyMap<string, Point[]>;
}

/**
 * `boxes` and the lines between them, laid out. `container` gives the options of each box with
 * members: ELK reads spacing and node placement per container, and applies its own defaults where a
 * container sets none.
 */
export async function runElk(
  { boxes, links }: { boxes: readonly LayoutBox[]; links: readonly LayoutLink[] },
  options: ElkOptions,
  container: (box: LayoutBox) => ElkOptions,
): Promise<ElkLayout> {
  const toElk = (box: LayoutBox): ElkNode =>
    box.members.length === 0
      ? { id: box.key, width: box.w, height: box.h }
      : { id: box.key, layoutOptions: { ...container(box) }, children: box.members.map(toElk) };
  const out = await (await elk()).layout({
    id: 'root',
    layoutOptions: { ...BASE, ...options },
    children: boxes.map(toElk),
    edges: links.map(({ id, src, dst }) => ({ id, sources: [src], targets: [dst] })),
  });
  const placed = new Map<string, Box>();
  const lines = new Map<string, Point[]>();
  const walk = (elkNode: ElkNode) => {
    for (const elkEdge of elkNode.edges ?? []) {
      const section = elkEdge.sections?.[0];
      if (section !== undefined) {
        lines.set(
          elkEdge.id,
          simplify([section.startPoint, ...(section.bendPoints ?? []), section.endPoint]),
        );
      }
    }
    for (const child of elkNode.children ?? []) {
      const { x = 0, y = 0, width = 0, height = 0 } = child;
      placed.set(child.id, { x, y, w: width, h: height });
      walk(child);
    }
  };
  walk(out);
  return { width: out.width ?? 0, height: out.height ?? 0, boxes: placed, lines };
}

/** Drops repeated points and those in the middle of a straight run. */
export function simplify(pts: readonly Point[]): Point[] {
  const out: Point[] = [];
  for (const point of pts) {
    const last = out.at(-1);
    if (
      last !== undefined &&
      Math.abs(last.x - point.x) < 0.01 &&
      Math.abs(last.y - point.y) < 0.01
    ) {
      continue;
    }
    const before = out.at(-2);
    if (
      before !== undefined &&
      last !== undefined &&
      ((Math.abs(before.x - last.x) < 0.01 && Math.abs(last.x - point.x) < 0.01) ||
        (Math.abs(before.y - last.y) < 0.01 && Math.abs(last.y - point.y) < 0.01))
    ) {
      out[out.length - 1] = point;
      continue;
    }
    out.push({ x: point.x, y: point.y });
  }
  return out;
}

/**
 * A route for an edge the layout left out (one only drawn while an end is lit): out of the
 * upper box's bottom, across halfway between them, into the lower box's top; side by side, from
 * one box's flank into the other's.
 */
export function elbow(firstBox: Box, secondBox: Box): Point[] {
  const ax = firstBox.x + firstBox.w / 2;
  const bx = secondBox.x + secondBox.w / 2;
  if (firstBox.y + firstBox.h <= secondBox.y) {
    const mid = (firstBox.y + firstBox.h + secondBox.y) / 2;
    return simplify([
      { x: ax, y: firstBox.y + firstBox.h },
      { x: ax, y: mid },
      { x: bx, y: mid },
      { x: bx, y: secondBox.y },
    ]);
  }
  if (secondBox.y + secondBox.h <= firstBox.y) {
    const mid = (secondBox.y + secondBox.h + firstBox.y) / 2;
    return simplify([
      { x: ax, y: firstBox.y },
      { x: ax, y: mid },
      { x: bx, y: mid },
      { x: bx, y: secondBox.y + secondBox.h },
    ]);
  }
  const ay = firstBox.y + firstBox.h / 2;
  const by = secondBox.y + secondBox.h / 2;
  const right = firstBox.x + firstBox.w <= secondBox.x;
  const from = right ? firstBox.x + firstBox.w : firstBox.x;
  const to = right ? secondBox.x : secondBox.x + secondBox.w;
  const mid = (from + to) / 2;
  return simplify([
    { x: from, y: ay },
    { x: mid, y: ay },
    { x: mid, y: by },
    { x: to, y: by },
  ]);
}
