// The system level's layout. No one setting of ELK reads best on every system, so each system is
// laid out with several, and the drawing that reads best in the room there is wins: few crossings,
// bends and long lines, at a zoom that keeps the names large. Pure: the same input gives the same
// drawings.
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs } from '../diagrams/geometry';
import type { ElkOptions, LayoutBox, LayoutLink, PlacedNode } from './elk';
import { runElk, simplify } from './elk';

/** ELK gets a card this much narrower at each side, so that no line meets one near a corner. */
const CORNER = 16;
/** Between a container's frame and its members. */
const PAD = 20;
/** More of it under the frame's title. */
const UNDER_TITLE = 10;
/** Around the drawing. */
const MARGIN = 12;

const SPACING: ElkOptions = {
  'elk.spacing.nodeNode': String(36 + CORNER * 2),
  'elk.spacing.edgeNode': String(14 + CORNER),
  'elk.spacing.edgeEdge': '12',
  'elk.spacing.portPort': '16',
  'elk.layered.spacing.nodeNodeBetweenLayers': '40',
  'elk.layered.spacing.edgeNodeBetweenLayers': '16',
  'elk.layered.spacing.edgeEdgeBetweenLayers': '12',
  'elk.layered.nodePlacement.strategy': 'NETWORK_SIMPLEX',
  // A line's end may slide along a card's edge, which is what keeps the lines straight.
  'elk.layered.nodePlacement.networkSimplex.nodeFlexibility.default': 'PORT_POSITION',
  'elk.layered.nodePlacement.favorStraightEdges': 'true',
};

const OPTIONS: ElkOptions = {
  ...SPACING,
  'elk.padding': '[top=0,left=0,bottom=0,right=0]',
  'elk.randomSeed': '5',
  'elk.layered.cycleBreaking.strategy': 'GREEDY',
  'elk.layered.highDegreeNodes.treatment': 'true',
  'elk.layered.crossingMinimization.hierarchicalSweepiness': '0.1',
  'elk.layered.thoroughness': '30',
  'elk.layered.unnecessaryBendpoints': 'false',
};

const layering = (strategy: string, more: ElkOptions = {}): ElkOptions => ({
  'elk.layered.layering.strategy': strategy,
  ...more,
});
const minWidth = (bound: number) =>
  layering('MIN_WIDTH', {
    'elk.layered.layering.minWidth.upperBoundOnWidth': String(bound),
    'elk.layered.layering.minWidth.upperLayerEstimationScalingFactor': '2',
  });
const coffmanGraham = (bound: number) =>
  layering('COFFMAN_GRAHAM', {
    'elk.layered.layering.coffmanGraham.layerBound': String(bound),
  });

/** The ways to assign boxes to ranks that are tried: together they drew the best map of each system. */
const LAYERINGS: readonly ElkOptions[] = [
  minWidth(2),
  minWidth(3),
  layering('NETWORK_SIMPLEX'),
  coffmanGraham(3),
];

/** With `titleRoom`, the members stand to the right of the container's title. */
const containerOptions = ({ w, h }: LayoutBox, titleRoom: boolean): ElkOptions => ({
  ...SPACING,
  'elk.padding': `[top=${PAD + UNDER_TITLE},left=${titleRoom ? w : PAD + CORNER},bottom=${PAD},right=${PAD + CORNER}]`,
  'elk.nodeSize.constraints': 'MINIMUM_SIZE',
  // Under layered `DOWN` + `INCLUDE_CHILDREN`, ELK transposes compound coordinates internally
  // without transposing `nodeSize.minimum`, so `(minHeight, minWidth)` enforces visual `(w, h)`.
  'elk.nodeSize.minimum': `(${h}, ${w})`,
});

/** One way to draw a system. */
export interface SystemLayout {
  width: number;
  height: number;
  /** Every box, containers before their members. */
  nodes: PlacedNode[];
  /** By link id, from `src` to `dst`. */
  lines: ReadonlyMap<string, Point[]>;
  /** What its lines cost the reader; the lower, the better. */
  cost: number;
}

/** What a line costs the reader: each crossing, bend and px of it, and each title it crosses. */
const COST = { crossing: 1.2, bend: 0.2, px: 1 / 2500, title: 1.5 } as const;
/** What a drawing costs at no zoom at all, over one at 100%. */
const SMALL = 18;

/** The zoom at which a drawing stands whole in `area`, at most 100%. */
export const fittingZoom = (
  drawing: { width: number; height: number },
  area: { w: number; h: number },
): number => Math.min(1, area.w / drawing.width, area.h / drawing.height);

/** The layout that reads best in `area`. */
export function bestLayout(
  layouts: readonly SystemLayout[],
  area: { w: number; h: number },
): SystemLayout | undefined {
  const total = (layout: SystemLayout) => layout.cost + (1 - fittingZoom(layout, area)) * SMALL;
  return layouts.toSorted((a, b) => total(a) - total(b))[0];
}

/** Every layout tried of `boxes`, with a line for each of `links`, which run downward but in cycles. */
export async function systemLayouts(
  boxes: readonly LayoutBox[],
  links: readonly LayoutLink[],
): Promise<SystemLayout[]> {
  const parents = new Map<string, string>();
  const note = (box: LayoutBox) => {
    for (const member of box.members) {
      parents.set(member.key, box.key);
      note(member);
    }
  };
  boxes.forEach(note);
  if (boxes.length === 0) {
    return [];
  }
  const given = boxes.map(narrowed);
  const turns = uniqueTurns([false, true].map((late) => backward(links, parents, late)));
  const layoutWith = async (
    turned: ReadonlySet<string>,
    layers: ElkOptions,
    titleRoom: ReadonlySet<string>,
  ): Promise<SystemLayout> => {
    const out = await runElk(
      {
        boxes: given,
        links: links.map((link) =>
          turned.has(link.id) ? { ...link, src: link.dst, dst: link.src } : link,
        ),
      },
      { ...OPTIONS, ...layers },
      (box) => containerOptions(box, titleRoom.has(box.key)),
    );
    const lines = new Map(
      Array.from(out.lines, ([id, points]) => [id, turned.has(id) ? points.toReversed() : points]),
    );
    return arranged(boxes, links, { boxes: out.boxes, lines });
  };
  const layouts = await Promise.all(
    turns.flatMap((turned) =>
      LAYERINGS.map(async (layers) => {
        const layout = await layoutWith(turned, layers, new Set());
        const crossed = crossedTitles(layout.nodes, [...layout.lines.values()]);
        return crossed.length === 0
          ? [layout]
          : [layout, await layoutWith(turned, layers, new Set(crossed))];
      }),
    ),
  );
  return layouts.flat();
}

const narrowed = (box: LayoutBox): LayoutBox =>
  box.members.length === 0
    ? { ...box, w: box.w - CORNER * 2 }
    : { ...box, members: box.members.map(narrowed) };

const uniqueTurns = (turns: readonly ReadonlySet<string>[]): ReadonlySet<string>[] =>
  turns.filter(
    (turned, i) => !turns.slice(0, i).some((other) => turned.symmetricDifference(other).size === 0),
  );

/**
 * The links to run upward, so that the boxes of each container, and those at the top, hold no
 * cycle: the links between two boxes that carry the most stay downward. Of equals the first does,
 * or with `late` the last. ELK breaks cycles over the whole nesting at once, which sends a line
 * around an open container that a link between its members could have spared.
 */
function backward(
  links: readonly LayoutLink[],
  parents: ReadonlyMap<string, string>,
  late: boolean,
): ReadonlySet<string> {
  const pathOf = (key: string): string[] => {
    const parent = parents.get(key);
    return parent === undefined ? [key] : [...pathOf(parent), key];
  };
  // The two boxes of one container (or of none) that hold a link's ends.
  const siblings = links.map(({ id, src, dst }) => {
    const [from, to] = [pathOf(src), pathOf(dst)];
    const at = from.findIndex((key, i) => key !== to[i]);
    return { id, from: from[at] ?? src, to: to[at] ?? dst };
  });
  const pairs = [...Map.groupBy(siblings, ({ from, to }) => `${from}\n${to}`).values()];
  const heaviest = (late ? pairs.toReversed() : pairs).toSorted((a, b) => b.length - a.length);
  const below = new Map<string, string[]>();
  const reaches = (from: string, to: string, seen = new Set<string>()): boolean => {
    if (from === to) {
      return true;
    }
    if (seen.has(from)) {
      return false;
    }
    seen.add(from);
    return (below.get(from) ?? []).some((next) => reaches(next, to, seen));
  };
  const turned = new Set<string>();
  for (const pair of heaviest) {
    const [first] = pair;
    if (first === undefined) {
      continue;
    }
    const closes = reaches(first.to, first.from);
    const [upper, lower] = closes ? [first.to, first.from] : [first.from, first.to];
    below.set(upper, [...(below.get(upper) ?? []), lower]);
    if (closes) {
      for (const { id } of pair) {
        turned.add(id);
      }
    }
  }
  return turned;
}

/** ELK's boxes and lines as the system level draws them, with what the lines cost. */
function arranged(
  boxes: readonly LayoutBox[],
  links: readonly LayoutLink[],
  placed: { boxes: ReadonlyMap<string, Box>; lines: ReadonlyMap<string, readonly Point[]> },
): SystemLayout {
  const nodes: PlacedNode[] = [];
  /** The boxes of one container go in reading order: down its ranks, and along each. */
  const inOrder = (siblings: readonly LayoutBox[]) =>
    siblings.toSorted((a, b) => {
      const [one, other] = [placed.boxes.get(a.key), placed.boxes.get(b.key)];
      return (one?.y ?? 0) - (other?.y ?? 0) || (one?.x ?? 0) - (other?.x ?? 0);
    });
  const place = (box: LayoutBox, parent: string | undefined) => {
    const at = placed.boxes.get(box.key);
    if (at === undefined) {
      return;
    }
    if (box.members.length === 0) {
      nodes.push({
        key: box.key,
        box: { ...at, x: at.x - CORNER, w: at.w + CORNER * 2 },
        parent,
        side: false,
      });
      return;
    }
    nodes.push({
      key: box.key,
      box: at,
      label: { ...at, w: box.w, h: box.h },
      parent,
      side: false,
    });
    for (const member of inOrder(box.members)) {
      place(member, box.key);
    }
  };
  for (const box of inOrder(boxes)) {
    place(box, undefined);
  }
  const frames = new Map(
    nodes.flatMap(({ key, box, label }) => (label === undefined ? [] : [[key, box] as const])),
  );
  const lines = new Map(
    links.flatMap(({ id, src, dst }) => {
      const points = placed.lines.get(id);
      if (points === undefined) {
        return [];
      }
      // A line that ends at an open container stops at its frame.
      const arriving = endingAt(points, frames.get(dst));
      const whole = endingAt(arriving.toReversed(), frames.get(src)).toReversed();
      return [[id, simplify(whole)] as const];
    }),
  );
  const titled = nodes.map(
    (node): PlacedNode =>
      node.label === undefined ? node : { ...node, label: titleSlot(node.box, node.label, lines) },
  );
  return moved({ nodes: titled, lines });
}

/** `points` up to where they first enter `box`. */
function endingAt(points: readonly Point[], box: Box | undefined): readonly Point[] {
  if (box === undefined) {
    return points;
  }
  const inside = ({ x, y }: Point) =>
    x > box.x + 0.01 && x < box.x + box.w - 0.01 && y > box.y + 0.01 && y < box.y + box.h - 0.01;
  const at = points.findIndex((point, i) => i > 0 && inside(point));
  const from = points[at - 1];
  const to = points[at];
  if (from === undefined || to === undefined) {
    return points;
  }
  // The run goes along one axis, and the line stops where it meets the box on that axis.
  const meet = (start: number, stop: number, low: number, length: number) =>
    start <= low || start >= low + length ? Math.min(Math.max(start, low), low + length) : stop;
  const edge =
    Math.abs(from.x - to.x) < 0.01
      ? { x: to.x, y: meet(from.y, to.y, box.y, box.h) }
      : { x: meet(from.x, to.x, box.x, box.w), y: to.y };
  return [...points.slice(0, at), edge];
}

/** Where vertical runs of `lines` cross the height `y`. */
const crossingsAt = (lines: Iterable<readonly Point[]>, y: number): number[] =>
  Array.from(lines).flatMap((points) =>
    [...adjacentPairs(points)].flatMap(([a, b]) =>
      Math.abs(a.x - b.x) < 1 && Math.min(a.y, b.y) <= y + 1 && Math.max(a.y, b.y) >= y - 1
        ? [a.x]
        : [],
    ),
  );

/**
 * Where a container's title stands across the top edge of `frame`: at the left, or at the first
 * place along the edge that no line crosses.
 */
function titleSlot(frame: Box, title: Box, lines: ReadonlyMap<string, readonly Point[]>): Box {
  const end = frame.x + frame.w;
  const crossed = crossingsAt(lines.values(), frame.y)
    .filter((x) => x > frame.x && x < end)
    .sort((a, b) => a - b);
  const free = [frame.x, ...crossed.map((x) => x + 2)].find(
    (x) => x + title.w <= (crossed.find((other) => other >= x) ?? end),
  );
  return { ...title, x: free ?? frame.x, y: frame.y - title.h / 2 };
}

/** The drawing moved to its margin, with its size and what its lines cost. */
function moved({
  nodes,
  lines,
}: {
  nodes: readonly PlacedNode[];
  lines: ReadonlyMap<string, readonly Point[]>;
}): SystemLayout {
  const boxes = nodes.flatMap(({ box, label }) => (label === undefined ? [box] : [box, label]));
  const points = Array.from(lines.values()).flat();
  const left = Math.min(...boxes.map(({ x }) => x), ...points.map(({ x }) => x)) - MARGIN;
  const top = Math.min(...boxes.map(({ y }) => y), ...points.map(({ y }) => y)) - MARGIN;
  const right = Math.max(...boxes.map(({ x, w }) => x + w), ...points.map(({ x }) => x));
  const bottom = Math.max(...boxes.map(({ y, h }) => y + h), ...points.map(({ y }) => y));
  const to = <At extends Point>(at: At): At => ({ ...at, x: at.x - left, y: at.y - top });
  const placed = nodes.map(
    (node): PlacedNode => ({
      ...node,
      box: to(node.box),
      ...(node.label !== undefined && { label: to(node.label) }),
    }),
  );
  const drawn = new Map(Array.from(lines, ([id, line]) => [id, line.map(to)]));
  return {
    width: Math.ceil(right - left + MARGIN),
    height: Math.ceil(bottom - top + MARGIN),
    nodes: placed,
    lines: drawn,
    cost: costOf(placed, [...drawn.values()]),
  };
}

/** The container of each title that a line crosses, once per line. */
const crossedTitles = (
  nodes: readonly PlacedNode[],
  lines: readonly (readonly Point[])[],
): string[] =>
  nodes.flatMap(({ key, label }) =>
    label === undefined
      ? []
      : crossingsAt(lines, label.y + label.h / 2)
          .filter((at) => at > label.x && at < label.x + label.w)
          .map(() => key),
  );

function costOf(nodes: readonly PlacedNode[], lines: readonly (readonly Point[])[]): number {
  const runs = lines.map((points) => [...adjacentPairs(points)]);
  const crosses = ([a, b]: [Point, Point], [c, d]: [Point, Point]): boolean => {
    const level = a.y === b.y;
    if (level === (c.y === d.y)) {
      return false;
    }
    const [[left, right], [top, bottom]] = level
      ? [
          [a, b],
          [c, d],
        ]
      : [
          [c, d],
          [a, b],
        ];
    return (
      top.x > Math.min(left.x, right.x) &&
      top.x < Math.max(left.x, right.x) &&
      left.y > Math.min(top.y, bottom.y) &&
      left.y < Math.max(top.y, bottom.y)
    );
  };
  const crossings = runs
    .flatMap((run, i) => runs.slice(i + 1).map((other) => [run, other] as const))
    .reduce(
      (count, [run, other]) =>
        count + run.reduce((sum, one) => sum + other.filter((two) => crosses(one, two)).length, 0),
      0,
    );
  const bends = lines.reduce((count, points) => count + Math.max(0, points.length - 2), 0);
  const length = runs
    .flat()
    .reduce((sum, [a, b]) => sum + Math.abs(a.x - b.x) + Math.abs(a.y - b.y), 0);
  const titles = crossedTitles(nodes, lines).length;
  return crossings * COST.crossing + bends * COST.bend + length * COST.px + titles * COST.title;
}
