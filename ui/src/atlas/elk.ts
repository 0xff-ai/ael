// The atlas layout: the Eclipse Layout Kernel's layered algorithm (elkjs), downward, with the
// compound hierarchy laid out in one pass (an open container's members inside it, edges crossing
// its border routed with the rest), orthogonal edge routing and crossing minimisation. A scoped
// level's interior sits in one frame, its stubs outside it. ELK is loaded on first use, so only
// the System Map pays for it. Pure in effect: the same boxes and links, in any order, give the
// same drawing.
import type { ElkExtendedEdge, ElkNode } from 'elkjs/lib/elk-api';
import { compareCodeUnits } from '../ael/keys';
import type { Box, Point } from '../diagrams/geometry';

export interface LayoutBox {
  key: string;
  w: number;
  h: number;
  /** Members drawn inside (an open container); `w` is then its least width, `h` its header's. */
  members: LayoutBox[];
  /** Outside the main region (a scoped level's stubs): left out of its frame. */
  side: boolean;
}

interface LayoutLink {
  id: string;
  src: string;
  dst: string;
  /** The endpoint drawn above the other; absent: the link runs from `src` down to `dst`. */
  upper?: string;
}

export interface PlacedNode {
  key: string;
  box: Box;
  /** An open container: its header row, which carries its title and controls. */
  label?: Box;
  /** The container this node is drawn inside, if any. */
  parent?: string;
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
  /** Around the main region (a scoped level's component), when asked for. */
  frame?: Box;
}

// Spacing, in CSS px.
export const MARGIN = 8;
/** The frame's title band, above its first rank. */
export const FRAME_HEAD = 28;
/** An open container's header row. */
export const HEADER = 32;
const INSET = 12;
const FRAME_ID = '\u0000frame';

const OPTIONS: Record<string, string> = {
  'elk.algorithm': 'layered',
  'elk.direction': 'DOWN',
  'elk.edgeRouting': 'ORTHOGONAL',
  'elk.hierarchyHandling': 'INCLUDE_CHILDREN',
  'elk.layered.crossingMinimization.strategy': 'LAYER_SWEEP',
  'elk.layered.nodePlacement.strategy': 'BRANDES_KOEPF',
  'elk.spacing.nodeNode': '20',
  'elk.layered.spacing.nodeNodeBetweenLayers': '40',
  'elk.spacing.edgeNode': '14',
  'elk.spacing.edgeEdge': '10',
  'elk.layered.spacing.edgeNodeBetweenLayers': '12',
  'elk.layered.spacing.edgeEdgeBetweenLayers': '8',
  'elk.spacing.componentComponent': '36',
  'elk.aspectRatio': '1.4',
  'elk.padding': `[top=${MARGIN},left=${MARGIN},bottom=${MARGIN},right=${MARGIN}]`,
  'elk.json.shapeCoords': 'ROOT',
  'elk.json.edgeCoords': 'ROOT',
  'elk.randomSeed': '1',
  // Edges into one node share their last run: fewer channels between ranks.
  'elk.layered.mergeEdges': 'true',
};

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

const byKey = (a: { key: string }, b: { key: string }) => compareCodeUnits(a.key, b.key);

function toElk(box: LayoutBox): ElkNode {
  if (box.members.length === 0) {
    return { id: box.key, width: box.w, height: box.h };
  }
  return {
    id: box.key,
    layoutOptions: {
      'elk.padding': `[top=${box.h + INSET / 2},left=${INSET},bottom=${INSET},right=${INSET}]`,
      'elk.nodeSize.constraints': 'MINIMUM_SIZE',
      // Under layered `DOWN` + `INCLUDE_CHILDREN`, ELK transposes compound coordinates internally
      // without transposing `nodeSize.minimum`, so `(minHeight, minWidth)` enforces visual `(w, h)`.
      'elk.nodeSize.minimum': `(${box.h + INSET}, ${box.w})`,
    },
    children: [...box.members].sort(byKey).map(toElk),
  };
}

export async function layoutAtlas(input: {
  nodes: readonly LayoutBox[];
  links: readonly LayoutLink[];
  frame?: boolean;
}): Promise<AtlasGeometry> {
  const nodes = [...input.nodes].sort(byKey);
  const links = [...input.links].sort((a, b) => compareCodeUnits(a.id, b.id));
  const sideKeys = new Set(nodes.filter((n) => n.side).map((n) => n.key));
  const main = nodes.filter((n) => !n.side);
  const framed = input.frame === true && main.length > 0;
  const children = framed
    ? [
        {
          id: FRAME_ID,
          layoutOptions: {
            'elk.padding': `[top=${FRAME_HEAD + INSET},left=${INSET + 8},bottom=${INSET + 8},right=${INSET + 8}]`,
          },
          children: main.map(toElk),
        },
        ...nodes.filter((n) => sideKeys.has(n.key)).map(toElk),
      ]
    : nodes.map(toElk);
  // ELK runs each edge from its source down to its target: the upper end is the source.
  const reversed = new Set<string>();
  const edges: ElkExtendedEdge[] = links.map((link) => {
    const flip = link.upper !== undefined && link.upper === link.dst;
    if (flip) {
      reversed.add(link.id);
    }
    return {
      id: link.id,
      sources: [flip ? link.dst : link.src],
      targets: [flip ? link.src : link.dst],
    };
  });
  const out = await (await elk()).layout({
    id: 'root',
    layoutOptions: OPTIONS,
    children,
    edges,
  });

  const placed: PlacedNode[] = [];
  let frame: Box | undefined;
  const boxOf = (elkNode: ElkNode): Box => ({
    x: elkNode.x ?? 0,
    y: elkNode.y ?? 0,
    w: elkNode.width ?? 0,
    h: elkNode.height ?? 0,
  });
  const heads = new Map<string, number>();
  const headOf = (boxes: readonly LayoutBox[]) => {
    for (const layoutBox of boxes) {
      if (layoutBox.members.length > 0) {
        heads.set(layoutBox.key, layoutBox.h);
      }
      headOf(layoutBox.members);
    }
  };
  headOf(nodes);
  const routed: RoutedEdge[] = [];
  const walk = (elkNode: ElkNode, parent: string | undefined) => {
    for (const elkEdge of elkNode.edges ?? []) {
      const section = elkEdge.sections?.[0];
      if (section === undefined) {
        continue;
      }
      const points = simplify([
        section.startPoint,
        ...(section.bendPoints ?? []),
        section.endPoint,
      ]);
      routed.push({ id: elkEdge.id, points: reversed.has(elkEdge.id) ? points.reverse() : points });
    }
    for (const child of elkNode.children ?? []) {
      if (child.id === FRAME_ID) {
        frame = boxOf(child);
        walk(child, undefined);
        continue;
      }
      const box = boxOf(child);
      const head = heads.get(child.id);
      placed.push({
        key: child.id,
        box,
        ...(head === undefined ? {} : { label: { x: box.x, y: box.y, w: box.w, h: head } }),
        ...(parent === undefined ? {} : { parent }),
        side: sideKeys.has(child.id),
      });
      walk(child, child.id);
    }
  };
  walk(out, undefined);
  return {
    width: Math.ceil(out.width ?? 0),
    height: Math.ceil(out.height ?? 0),
    nodes: placed,
    edges: routed.sort((a, b) => compareCodeUnits(a.id, b.id)),
    ...(frame === undefined ? {} : { frame }),
  };
}

/** Drops repeated points and those in the middle of a straight run. */
function simplify(pts: readonly Point[]): Point[] {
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
