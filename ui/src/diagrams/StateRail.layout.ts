// State rail: a state's lifecycle as stations on one horizontal track. Transitions between
// neighbouring stations ride the track; every other transition (backward, or skipping
// stations) is a return path that drops below the names, runs along its own level and rises
// into its destination.
import type { Graph } from '../ael/graph';
import type { StateSpec, Transition } from '../ael/schema';
import type { Box, Drawing, Label, Rect, Stroke } from './geometry';
import { chevron, extent, REF_H, refWidth, square, textLabel, textWidth } from './geometry';
import type { Measure } from './measure';

/** The document column; a wider rail scrolls inside it. */
export const RAIL_WIDTH = 640;

/** The state fields the rail draws. */
export const STATE_RAIL_FIELDS = [
  'phases',
  'transitions',
] as const satisfies readonly (keyof StateSpec)[];

const MARGIN = 8;
const STATION = 10;
const INITIAL = 14;
const MIN_SPACING = 160;
/** Space around the widest ref over a segment. */
const SEGMENT_PAD = 32;
const REF_STACK_GAP = 4;
/** The lowest ref's bottom sits this far above the track. */
const REF_CLEAR = 10;
const NAMES_DY = 12;
const ROW_H = 20;
const RETURN_DY = 68;
const RETURN_STEP = 32;
/** A return label's bottom sits this far above its run. */
const RETURN_LABEL_RISE = 6;
const MIN_STUB = 24;
/** A stub reaches half the station name plus this, so a drop always clears the name. */
const STUB_PAD = 12;
/** Between neighbouring ports on one side of a station. */
const PORT_STEP = 8;
/** Clearance between a vertical and any label beside it, and between labels on a line. */
const GAP = 8;
const OFF_GAP = 32;
/** Least space between the furniture of neighbouring stations. */
const NAME_GAP = 24;
const OFF_LABEL = 'No transitions declared';
const CHEVRON_CLEAR = 3;

interface Station {
  state: string;
  /** Where the station's name is drawn. */
  name: Box;
  x: number;
  initial: boolean;
}

interface RailTransition {
  /** Index into the state's `transitions`. */
  index: number;
  route: 'forward' | 'return';
  /** Return paths only: 0 is the level nearest the track. */
  level?: number;
  /** The track segment (forward) or the drop, run and rise (return). */
  path: Stroke;
  refs: Label[];
  condition?: Label;
}

interface StateRailGeometry extends Drawing {
  /** Centre line of the track. */
  track: number;
  stations: Station[];
  /** States no transition touches, beside the line. */
  offLine: Station[];
  transitions: RailTransition[];
}

interface StateRailInput {
  spec: StateSpec;
  graph: Graph;
}

interface ReturnPath {
  index: number;
  from: number;
  to: number;
  level: number;
}

type Side = 'left' | 'right';

type NamedTransition = Omit<Transition, 'from' | 'to'> & { from: string; to: string };

/** What the rail holds, before it has coordinates. */
interface RailPlan {
  graph: Graph;
  measure: Measure;
  transitions: readonly NamedTransition[];
  /** The states on the track, left to right. */
  line: readonly string[];
  /** The states no transition touches. */
  offStates: readonly string[];
  initial: string | undefined;
  /** Per station: the width of its name. */
  nameWidths: readonly number[];
  /** Per station: how far its innermost port sits from its centre. */
  stubs: readonly number[];
  /** Per segment (station `i` to `i + 1`): the transitions that ride it. */
  forward: readonly (readonly number[])[];
  /** Every other transition, by level. */
  returns: readonly ReturnPath[];
  /** The rank of a return path's port on its side of a station, by `portKey`. */
  ports: ReadonlyMap<string, number>;
  portCounts: readonly Record<Side, number>[];
}

/** The coordinates every placement step shares. */
interface RailFrame {
  /** Per station: its centre. */
  xs: readonly number[];
  trackY: number;
}

interface Deficit {
  segment: number;
  by: number;
}

const portKey = (returnPath: ReturnPath, side: Side) => `${returnPath.index}:${side}`;

/** The width of items set side by side, `GAP` apart. */
const rowWidth = (widths: readonly number[]) =>
  widths.reduce((a, b) => a + b, 0) + GAP * Math.max(0, widths.length - 1);

const returnLabelWidths = (
  transition: Pick<NamedTransition, 'via' | 'condition'>,
  graph: Graph,
  measure: Measure,
) => [
  ...transition.via.map((k) => refWidth(k, graph, measure)),
  ...(transition.condition === undefined ? [] : [textWidth(transition.condition, 'note', measure)]),
];

/** Splits transitions into those that ride a segment and the return paths, with their levels. */
function routeTransitions(transitions: readonly NamedTransition[], line: readonly string[]) {
  const at = new Map(line.map((s, i) => [s, i]));
  const forward = line.map(() => [] as number[]);
  const returns: ReturnPath[] = [];
  for (const [index, transition] of transitions.entries()) {
    const from = at.get(transition.from) ?? 0;
    const to = at.get(transition.to) ?? 0;
    if (to === from + 1) {
      forward[from]?.push(index);
    } else {
      returns.push({ index, from, to, level: 0 });
    }
  }
  // Outermost span lowest: shorter spans nearer the track.
  const byLevel = returns
    .toSorted(
      (a, b) =>
        Math.abs(a.to - a.from) - Math.abs(b.to - b.from) ||
        Math.min(a.from, a.to) - Math.min(b.from, b.to) ||
        a.index - b.index,
    )
    .map((returnPath, level) => ({ ...returnPath, level }));
  return { forward, returns: byLevel };
}

/**
 * Ports: a return path leaves from the right of its source and arrives at the left of its
 * destination. On one side of a station, runs that pass back under the station take the
 * inner ports (shallowest innermost) and runs heading away take the outer ones (deepest
 * innermost); in that order no drop or rise crosses a run that shares its station.
 */
function assignPorts(line: readonly string[], returns: readonly ReturnPath[]) {
  const ports = new Map<string, number>();
  const assign = (station: number, side: Side): number => {
    const here = returns.filter((r) => (side === 'right' ? r.from : r.to) === station);
    const away = ({ from, to }: ReturnPath) => (side === 'right' ? to > from : from < to);
    const ordered = [
      ...here.filter((r) => !away(r)).sort((a, b) => a.level - b.level),
      ...here.filter(away).sort((a, b) => b.level - a.level),
    ];
    for (const [rank, returnPath] of ordered.entries()) {
      ports.set(portKey(returnPath, side), rank);
    }
    return ordered.length;
  };
  const portCounts = line.map((_, i) => ({ left: assign(i, 'left'), right: assign(i, 'right') }));
  return { ports, portCounts };
}

function planRail({ spec, graph }: StateRailInput, measure: Measure): RailPlan {
  const states = (spec.phases ?? []).map((p) => p.name);
  const transitions = (spec.transitions ?? []).map((transition) => ({
    ...transition,
    from: transition.from.name,
    to: transition.to.name,
  }));
  const touched = new Set(transitions.flatMap((t) => [t.from, t.to]));
  const line = [
    ...states.filter((s) => touched.has(s)),
    ...[...touched].filter((s) => !states.includes(s)),
  ];
  const { forward, returns } = routeTransitions(transitions, line);
  const nameWidths = line.map((s) => textWidth(s, 'strong', measure));
  const stubs = nameWidths.map((w) => Math.max(MIN_STUB, w / 2 + STUB_PAD));
  // Self-loops span only their own station's left and right stubs, so widen the stub to fit
  // their label instead of trying to widen an adjacent inter-station segment.
  for (const { index, from, to } of returns) {
    const transition = transitions[index];
    if (from !== to || transition === undefined) {
      continue;
    }
    const need = rowWidth(returnLabelWidths(transition, graph, measure));
    if (need > 0) {
      stubs[from] = Math.max(stubs[from] ?? 0, Math.ceil(need / 2) + GAP);
    }
  }
  return {
    graph,
    measure,
    transitions,
    line,
    offStates: states.filter((s) => !touched.has(s)),
    initial: states[0],
    nameWidths,
    stubs,
    forward,
    returns,
    ...assignPorts(line, returns),
  };
}

const stationSize = (plan: RailPlan, state: string | undefined) =>
  state === plan.initial ? INITIAL : STATION;

const portOffset = (plan: RailPlan, station: number, rank: number) =>
  (plan.stubs[station] ?? 0) + PORT_STEP * rank;

/** How far a station's furniture (name, ports) reaches to one side. */
function reach(plan: RailPlan, station: number, side: Side): number {
  const portCount = plan.portCounts[station]?.[side] ?? 0;
  return portCount > 0
    ? portOffset(plan, station, portCount - 1)
    : (plan.nameWidths[station] ?? 0) / 2;
}

const refsOn = (plan: RailPlan, segment: number) =>
  (plan.forward[segment] ?? []).flatMap((index) => plan.transitions[index]?.via ?? []);

/** The width of a segment's conditions, set side by side. */
const conditionsWidth = ({ forward, transitions, measure }: RailPlan, segment: number) =>
  rowWidth(
    (forward[segment] ?? []).flatMap((index) => {
      const condition = transitions[index]?.condition;
      return condition === undefined ? [] : [textWidth(condition, 'note', measure)];
    }),
  );

/** Per segment: the least distance between its stations that fits what they and it carry. */
function segmentWidths(plan: RailPlan): number[] {
  return plan.line.slice(0, -1).map((_, segment) => {
    const refs = refsOn(plan, segment).map((k) => refWidth(k, plan.graph, plan.measure));
    const condition = conditionsWidth(plan, segment);
    const left = reach(plan, segment, 'right');
    const right = reach(plan, segment + 1, 'left');
    return Math.ceil(
      Math.max(
        MIN_SPACING,
        Math.max(0, ...refs) + SEGMENT_PAD,
        left + right + NAME_GAP,
        condition > 0 ? 2 * (Math.max(left, right) + GAP) + condition : 0,
      ),
    );
  });
}

const stackHeight = (refCount: number) =>
  refCount * REF_H + Math.max(0, refCount - 1) * REF_STACK_GAP;

function frameOf(plan: RailPlan, widths: readonly number[]): RailFrame {
  const xs: number[] = [];
  let x = MARGIN + Math.max(reach(plan, 0, 'left'), stationSize(plan, plan.line[0]) / 2);
  for (const [i] of plan.line.entries()) {
    xs.push(x);
    x += widths[i] ?? 0;
  }
  // Vertical zones from the tallest ref stack down.
  const tallest = Math.max(0, ...plan.line.slice(0, -1).map((_, i) => refsOn(plan, i).length));
  const trackY = Math.max(
    tallest > 0 ? stackHeight(tallest) + REF_CLEAR : 0,
    plan.offStates.length > 0 ? 16 + REF_CLEAR : 0,
    INITIAL / 2,
  );
  return { xs, trackY };
}

/** The track's ends: the outermost ports, or stations where a side has none. */
function trackEnds(plan: RailPlan, { xs }: RailFrame) {
  const portReach = (i: number, side: Side) =>
    (plan.portCounts[i]?.[side] ?? 0) > 0 ? reach(plan, i, side) : 0;
  return {
    left: Math.min(...xs.map((x, i) => x - portReach(i, 'left'))),
    right: Math.max(...xs.map((x, i) => x + portReach(i, 'right'))),
  };
}

function placeStations(plan: RailPlan, { xs, trackY }: RailFrame) {
  return plan.line.map((state, i) => {
    const x = xs[i] ?? 0;
    const nameX = x - (plan.nameWidths[i] ?? 0) / 2;
    const label = textLabel(state, 'strong', nameX, trackY + NAMES_DY, plan.measure);
    const rect: Rect = { box: square({ x, y: trackY }, stationSize(plan, state)), fill: 'ink' };
    const station: Station = { state, name: label.box, x, initial: state === plan.initial };
    return { label, rect, station };
  });
}

/** Forward transitions: refs stacked over their segment, conditions in a row under it. */
function placeForward(plan: RailPlan, { xs, trackY }: RailFrame): RailTransition[] {
  const { graph, measure, transitions } = plan;
  return plan.forward.flatMap((members, segment) => {
    const from = xs[segment] ?? 0;
    const to = xs[segment + 1] ?? 0;
    const middle = (from + to) / 2;
    let refY = trackY - REF_CLEAR - stackHeight(refsOn(plan, segment).length);
    let conditionX = middle - conditionsWidth(plan, segment) / 2;
    return members.flatMap((index): RailTransition[] => {
      const transition = transitions[index];
      if (transition === undefined) {
        return [];
      }
      const refs = transition.via.map((key): Label => {
        const w = refWidth(key, graph, measure);
        const box = { x: middle - w / 2, y: refY, w, h: REF_H };
        refY += REF_H + REF_STACK_GAP;
        return { box, content: { kind: 'ref', key } };
      });
      const condition =
        transition.condition === undefined
          ? undefined
          : textLabel(transition.condition, 'note', conditionX, trackY + NAMES_DY, measure, {
              h: ROW_H,
            });
      conditionX += condition === undefined ? 0 : condition.box.w + GAP;
      const path = [
        { x: from, y: trackY },
        { x: to, y: trackY },
      ];
      return [{ index, route: 'forward', path, refs, condition }];
    });
  });
}

function portX(plan: RailPlan, { xs }: RailFrame, returnPath: ReturnPath, side: Side): number {
  const station = side === 'right' ? returnPath.from : returnPath.to;
  const offset = portOffset(plan, station, plan.ports.get(portKey(returnPath, side)) ?? 0);
  return (xs[station] ?? 0) + (side === 'right' ? offset : -offset);
}

/**
 * The stretch of a return path's run that holds its label: no deeper path's vertical passes
 * through it. `fits` is false when none is `need` wide, and the stretch is then the widest.
 */
function labelStretch(plan: RailPlan, frame: RailFrame, returnPath: ReturnPath, need: number) {
  const exit = portX(plan, frame, returnPath, 'right');
  const entry = portX(plan, frame, returnPath, 'left');
  const left = Math.min(exit, entry);
  const right = Math.max(exit, entry);
  const verticals = plan.returns
    .filter((o) => o.level > returnPath.level)
    .flatMap((o) => [portX(plan, frame, o, 'right'), portX(plan, frame, o, 'left')])
    .filter((x) => x > left && x < right)
    .sort((a, b) => a - b);
  const free = gaps(left, right, verticals);
  const centre = (left + right) / 2;
  const [fitting] = free
    .filter(([start, end]) => end - start >= need)
    .sort((a, b) => distance(a, centre) - distance(b, centre));
  const [widest] = free.toSorted((a, b) => b[1] - b[0] - (a[1] - a[0]));
  const [lo, hi] = fitting ?? widest ?? [left, right];
  return { lo, hi, centre, fits: fitting !== undefined };
}

/** Return paths, each with its label on its run. `deficit`: the first label that does not fit. */
function placeReturns(plan: RailPlan, frame: RailFrame) {
  const { graph, measure } = plan;
  const { xs, trackY } = frame;
  let deficit: Deficit | null = null;
  const placed = plan.returns.flatMap((returnPath): RailTransition[] => {
    const transition = plan.transitions[returnPath.index];
    if (transition === undefined) {
      return [];
    }
    const exit = portX(plan, frame, returnPath, 'right');
    const entry = portX(plan, frame, returnPath, 'left');
    const runY = trackY + RETURN_DY + RETURN_STEP * returnPath.level;
    const path = [
      { x: exit, y: trackY },
      { x: exit, y: runY },
      { x: entry, y: runY },
      { x: entry, y: trackY },
    ];
    const widths = returnLabelWidths(transition, graph, measure);
    const need = rowWidth(widths);
    const { lo, hi, centre, fits } = labelStretch(plan, frame, returnPath, need);
    if (!fits && deficit === null && plan.line.length > 1) {
      const under = xs.findLastIndex((station) => station <= (lo + hi) / 2);
      const segment = Math.min(Math.max(0, under), plan.line.length - 2);
      deficit = { segment, by: need - (hi - lo) };
    }
    const top = runY - RETURN_LABEL_RISE - ROW_H;
    let x = Math.max(lo, Math.min(centre - need / 2, hi - need));
    const refs = transition.via.map((key, i): Label => {
      const w = widths[i] ?? 0;
      const box = { x, y: top, w, h: REF_H };
      x += w + GAP;
      return { box, content: { kind: 'ref', key } };
    });
    const condition =
      transition.condition === undefined
        ? undefined
        : textLabel(transition.condition, 'note', x, top, measure, { h: ROW_H });
    const { index, level } = returnPath;
    return [{ index, route: 'return', level, path, refs, condition }];
  });
  return { placed, deficit: deficit as Deficit | null };
}

/** The states off the line, in a row from `left`, under their caption. */
function placeOffLine(plan: RailPlan, { trackY }: RailFrame, left: number) {
  const { measure, offStates } = plan;
  const labels: Label[] = [];
  const rects: Rect[] = [];
  const stations: Station[] = [];
  if (offStates.length > 0) {
    labels.push(textLabel(OFF_LABEL, 'section', left, trackY - REF_CLEAR - 16, measure));
  }
  let stationLeft = left;
  for (const state of offStates) {
    const w = textWidth(state, 'strong', measure);
    const x = stationLeft + Math.max(STATION, w) / 2;
    const name = textLabel(state, 'strong', x - w / 2, trackY + NAMES_DY, measure, {
      tone: 'secondary',
    });
    rects.push({ box: square({ x, y: trackY }, STATION), fill: 'none', outline: 'rail' });
    labels.push(name);
    stations.push({ state, name: name.box, x, initial: state === plan.initial });
    stationLeft += Math.max(STATION, w) + OFF_GAP;
  }
  return { labels, rects, stations };
}

const labelsOf = (transitions: readonly RailTransition[]): Label[] =>
  transitions.flatMap(({ refs, condition }) =>
    condition === undefined ? refs : [...refs, condition],
  );

/** Places the rail with `widths` between its stations. */
function placeRail(
  plan: RailPlan,
  widths: readonly number[],
): { geometry: StateRailGeometry; deficit: Deficit | null } {
  const frame = frameOf(plan, widths);
  const { xs, trackY } = frame;
  const stations = placeStations(plan, frame);
  const forward = placeForward(plan, frame);
  const returns = placeReturns(plan, frame);
  const lineLabels = [
    ...stations.map(({ label }) => label),
    ...labelsOf(forward),
    ...labelsOf(returns.placed),
  ];

  const hasLine = plan.line.length > 0;
  const ends = trackEnds(plan, frame);
  const track: Stroke[] = hasLine
    ? [
        [
          { x: ends.left, y: trackY },
          { x: ends.right, y: trackY },
        ],
      ]
    : [];
  const arrivals = new Set([
    ...plan.forward.flatMap((members, segment) => (members.length > 0 ? [segment + 1] : [])),
    ...plan.returns.map(({ to }) => to),
  ]);
  const chevrons = [...arrivals].map((i) => {
    const half = stationSize(plan, plan.line[i]) / 2;
    return chevron({ x: (xs[i] ?? 0) - half - CHEVRON_CLEAR, y: trackY }, 'right');
  });

  // Off the line, right of everything on it.
  const lineRight = Math.max(MARGIN, ends.right, ...lineLabels.map(({ box }) => box.x + box.w));
  const offLine = placeOffLine(plan, frame, hasLine ? lineRight + OFF_GAP : MARGIN);

  const strokes = [...track, ...returns.placed.map(({ path }) => path), ...chevrons];
  const rects = [...stations.map(({ rect }) => rect), ...offLine.rects];
  const labels = [...lineLabels, ...offLine.labels];
  const geometry = {
    ...extent({ strokes, rects, labels }, RAIL_WIDTH),
    strokes,
    rects,
    labels,
    track: trackY,
    stations: stations.map(({ station }) => station),
    offLine: offLine.stations,
    transitions: [...forward, ...returns.placed],
  };
  return { geometry, deficit: returns.deficit };
}

/**
 * Lays out `spec.phases` / `spec.transitions`. Width grows past RAIL_WIDTH when needed: while a
 * return path's label does not fit on its run, the segment above it widens and the rail is
 * placed again, a bounded number of times.
 */
export function layoutStateRail(input: StateRailInput, measure: Measure): StateRailGeometry {
  const plan = planRail(input, measure);
  const widths = segmentWidths(plan);
  const maxRounds = 4 * (plan.returns.length + 1);
  let placed = placeRail(plan, widths);
  for (let round = 0; placed.deficit !== null && round < maxRounds; round++) {
    const { segment, by } = placed.deficit;
    widths[segment] = (widths[segment] ?? 0) + Math.ceil(by);
    placed = placeRail(plan, widths);
  }
  return placed.geometry;
}

/** The open stretches of [start, end] at least GAP away from its ends and from every vertical. */
function gaps(start: number, end: number, verticals: number[]): [number, number][] {
  const out: [number, number][] = [];
  let lo = start + GAP;
  for (const vertical of verticals) {
    if (vertical - GAP > lo) {
      out.push([lo, vertical - GAP]);
    }
    lo = Math.max(lo, vertical + GAP);
  }
  if (end - GAP > lo) {
    out.push([lo, end - GAP]);
  }
  return out;
}

const distance = ([lo, hi]: [number, number], x: number): number => Math.max(lo - x, 0, x - hi);
