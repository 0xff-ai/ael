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

/** Lays out `spec.phases` / `spec.transitions`. Width grows past RAIL_WIDTH when needed. */
export function layoutStateRail(
  { spec, graph }: StateRailInput,
  measure: Measure,
): StateRailGeometry {
  const states = (spec.phases ?? []).map((p) => p.name);
  const transitions = (spec.transitions ?? []).map((t) => ({
    ...t,
    from: t.from.name,
    to: t.to.name,
  }));
  const touched = new Set(transitions.flatMap((t) => [t.from, t.to]));
  const line = [
    ...states.filter((s) => touched.has(s)),
    ...[...touched].filter((s) => !states.includes(s)),
  ];
  const offStates = states.filter((s) => !touched.has(s));
  const at = new Map(line.map((s, i) => [s, i]));
  const indexOf = (s: string): number => at.get(s) ?? 0;
  const initial = states[0];

  const nameW = line.map((s) => textWidth(s, 'strong', measure));
  const stub = nameW.map((w) => Math.max(MIN_STUB, w / 2 + STUB_PAD));
  const half = (i: number) => (line[i] === initial ? INITIAL : STATION) / 2;

  const rowWidth = (widths: number[]) =>
    widths.reduce((a, b) => a + b, 0) + GAP * Math.max(0, widths.length - 1);
  const returnLabelWidths = (t: Pick<Transition, 'via' | 'condition'>) => [
    ...t.via.map((k) => refWidth(k, graph, measure)),
    ...(t.condition === undefined ? [] : [textWidth(t.condition, 'note', measure)]),
  ];

  // Forward transitions grouped by segment (i -> i+1); everything else is a return path.
  const forward = line.map(() => [] as number[]);
  const returns: ReturnPath[] = [];
  transitions.forEach((t, index) => {
    const from = indexOf(t.from);
    const to = indexOf(t.to);
    if (to === from + 1) {
      forward[from]?.push(index);
    } else {
      returns.push({ index, from, to, level: 0 });
    }
  });
  // Self-loops span only their own station's left and right stubs, so widen the stub to fit
  // their label instead of trying to widen an adjacent inter-station segment.
  for (const r of returns) {
    if (r.from !== r.to) {
      continue;
    }
    const t = transitions[r.index];
    if (t === undefined) {
      continue;
    }
    const need = rowWidth(returnLabelWidths(t));
    if (need > 0) {
      stub[r.from] = Math.max(stub[r.from] ?? 0, Math.ceil(need / 2) + GAP);
    }
  }
  // Outermost span lowest: shorter spans nearer the track.
  returns
    .sort(
      (a, b) =>
        Math.abs(a.to - a.from) - Math.abs(b.to - b.from) ||
        Math.min(a.from, a.to) - Math.min(b.from, b.to) ||
        a.index - b.index,
    )
    .forEach((r, level) => {
      r.level = level;
    });

  // Ports: a return path leaves from the right of its source and arrives at the left of its
  // destination. On one side of a station, runs that pass back under the station take the
  // inner ports (shallowest innermost) and runs heading away take the outer ones (deepest
  // innermost); in that order no drop or rise crosses a run that shares its station.
  const ports = new Map<string, number>(); // `${index}:${side}` -> offset rank
  const portCount = line.map(() => ({ left: 0, right: 0 }));
  for (const [i] of line.entries()) {
    for (const side of ['left', 'right'] as const) {
      const here = returns.filter((r) => (side === 'right' ? r.from : r.to) === i);
      const away = (r: ReturnPath) => (side === 'right' ? r.to > r.from : r.from < r.to);
      const ordered = [
        ...here.filter((r) => !away(r)).sort((a, b) => a.level - b.level),
        ...here.filter(away).sort((a, b) => b.level - a.level),
      ];
      ordered.forEach((r, rank) => {
        ports.set(`${r.index}:${side}`, rank);
      });
      const count = portCount[i];
      if (count !== undefined) {
        count[side] = ordered.length;
      }
    }
  }
  const portOffset = (i: number, rank: number) => (stub[i] ?? 0) + PORT_STEP * rank;
  /** How far a station's furniture (name, ports) reaches to one side. */
  const reach = (i: number, side: Side) => {
    const n = portCount[i]?.[side] ?? 0;
    return n > 0 ? portOffset(i, n - 1) : (nameW[i] ?? 0) / 2;
  };

  const refsOn = (seg: number) => (forward[seg] ?? []).flatMap((ti) => transitions[ti]?.via ?? []);
  const conditionsOn = (seg: number) =>
    (forward[seg] ?? []).flatMap((ti) => {
      const g = transitions[ti]?.condition;
      return g === undefined ? [] : [g];
    });

  const baseSpacing = line.slice(0, -1).map((_, i) => {
    const refs = refsOn(i).map((k) => refWidth(k, graph, measure));
    const condition = rowWidth(conditionsOn(i).map((g) => textWidth(g, 'note', measure)));
    const left = reach(i, 'right');
    const right = reach(i + 1, 'left');
    return Math.ceil(
      Math.max(
        MIN_SPACING,
        Math.max(0, ...refs) + SEGMENT_PAD,
        left + right + NAME_GAP,
        condition > 0 ? 2 * (Math.max(left, right) + GAP) + condition : 0,
      ),
    );
  });

  const extra = baseSpacing.map(() => 0);
  const maxRounds = 4 * (returns.length + 1);
  let placed = place();
  for (let round = 0; placed.deficit !== null && round < maxRounds; round++) {
    const { segment, by } = placed.deficit;
    extra[segment] = (extra[segment] ?? 0) + Math.ceil(by);
    placed = place();
  }
  return placed.geometry;

  function place(): {
    geometry: StateRailGeometry;
    deficit: { segment: number; by: number } | null;
  } {
    const xs: number[] = [];
    let x = MARGIN + Math.max(reach(0, 'left'), half(0));
    for (const [i] of line.entries()) {
      xs.push(x);
      x += (baseSpacing[i] ?? 0) + (extra[i] ?? 0);
    }
    const xOf = (i: number) => xs[i] ?? 0;
    const portX = (r: ReturnPath, side: Side) => {
      const i = side === 'right' ? r.from : r.to;
      const rank = ports.get(`${r.index}:${side}`) ?? 0;
      return xOf(i) + (side === 'right' ? 1 : -1) * portOffset(i, rank);
    };

    // Vertical zones from the tallest ref stack down.
    const stackH = (n: number) => n * REF_H + Math.max(0, n - 1) * REF_STACK_GAP;
    const tallest = Math.max(0, ...line.slice(0, -1).map((_, i) => refsOn(i).length));
    const T = Math.max(
      tallest > 0 ? stackH(tallest) + REF_CLEAR : 0,
      offStates.length > 0 ? 16 + REF_CLEAR : 0,
      INITIAL / 2,
    );
    const runY = (r: ReturnPath) => T + RETURN_DY + RETURN_STEP * r.level;

    const labels: Label[] = [];
    const stations: Station[] = [];
    const rects: Rect[] = [];
    const strokes: Stroke[] = [];
    const out: RailTransition[] = [];
    const arrivals = new Set<number>();

    // Track: from the outermost left port to the outermost right port.
    const lefts = line.map(
      (_, i) => xOf(i) - ((portCount[i]?.left ?? 0) > 0 ? reach(i, 'left') : 0),
    );
    const rights = line.map(
      (_, i) => xOf(i) + ((portCount[i]?.right ?? 0) > 0 ? reach(i, 'right') : 0),
    );
    if (line.length > 0) {
      strokes.push([
        { x: Math.min(...lefts), y: T },
        { x: Math.max(...rights), y: T },
      ]);
    }

    for (const [i, s] of line.entries()) {
      const size = s === initial ? INITIAL : STATION;
      rects.push({ box: square({ x: xOf(i), y: T }, size), fill: 'ink' });
      const name = textLabel(s, 'strong', xOf(i) - (nameW[i] ?? 0) / 2, T + NAMES_DY, measure);
      labels.push(name);
      stations.push({ state: s, name: name.box, x: xOf(i), initial: s === initial });
    }

    for (const [seg, members] of forward.entries()) {
      if (members.length === 0) {
        continue;
      }
      const mid = (xOf(seg) + xOf(seg + 1)) / 2;
      const count = refsOn(seg).length;
      let y = T - REF_CLEAR - stackH(count);
      const conditions = conditionsOn(seg);
      const conditionW = conditions.map((g) => textWidth(g, 'note', measure));
      let gx = mid - rowWidth(conditionW) / 2;
      for (const ti of members) {
        const t = transitions[ti];
        if (t === undefined) {
          continue;
        }
        const refs = t.via.map((key) => {
          const w = refWidth(key, graph, measure);
          const label: Label = {
            box: { x: mid - w / 2, y, w, h: REF_H },
            content: { kind: 'ref', key },
          };
          y += REF_H + REF_STACK_GAP;
          return label;
        });
        let condition: Label | undefined;
        if (t.condition !== undefined) {
          condition = textLabel(t.condition, 'note', gx, T + NAMES_DY, measure, { h: ROW_H });
          gx += condition.box.w + GAP;
        }
        labels.push(...refs, ...(condition === undefined ? [] : [condition]));
        out.push({
          index: ti,
          route: 'forward',
          path: [
            { x: xOf(seg), y: T },
            { x: xOf(seg + 1), y: T },
          ],
          refs,
          ...(condition === undefined ? {} : { condition }),
        });
      }
      arrivals.add(seg + 1);
    }

    let deficit: { segment: number; by: number } | null = null;
    for (const r of returns) {
      const t = transitions[r.index];
      if (t === undefined) {
        continue;
      }
      const exit = portX(r, 'right');
      const entry = portX(r, 'left');
      const y = runY(r);
      const path: Stroke = [
        { x: exit, y: T },
        { x: exit, y },
        { x: entry, y },
        { x: entry, y: T },
      ];
      strokes.push(path);
      arrivals.add(r.to);

      // The label line (refs, then the condition) sits in a stretch of the run that no deeper
      // path's vertical passes through.
      const widths = returnLabelWidths(t);
      const need = rowWidth(widths);
      const a = Math.min(exit, entry);
      const b = Math.max(exit, entry);
      const verticals = returns
        .filter((o) => o.level > r.level)
        .flatMap((o) => [portX(o, 'right'), portX(o, 'left')])
        .filter((v) => v > a && v < b)
        .sort((p, q) => p - q);
      const free = gaps(a, b, verticals);
      const centre = (a + b) / 2;
      const fitting = free
        .filter(([lo, hi]) => hi - lo >= need)
        .sort((p, q) => distance(p, centre) - distance(q, centre))[0];
      const chosen = fitting ?? free.sort((p, q) => q[1] - q[0] - (p[1] - p[0]))[0] ?? [a, b];
      if (fitting === undefined && deficit === null && line.length > 1) {
        const midpoint = (chosen[0] + chosen[1]) / 2;
        const segment = Math.min(
          Math.max(
            0,
            xs.findLastIndex((sx) => sx <= midpoint),
          ),
          Math.max(0, line.length - 2),
        );
        deficit = { segment, by: need - (chosen[1] - chosen[0]) };
      }
      const start = Math.max(chosen[0], Math.min(centre - need / 2, chosen[1] - need));
      const top = y - RETURN_LABEL_RISE - ROW_H;
      let lx = start;
      const refs = t.via.map((key, k) => {
        const w = widths[k] ?? 0;
        const label: Label = { box: { x: lx, y: top, w, h: REF_H }, content: { kind: 'ref', key } };
        lx += w + GAP;
        return label;
      });
      const condition =
        t.condition === undefined
          ? undefined
          : textLabel(t.condition, 'note', lx, top, measure, { h: ROW_H });
      labels.push(...refs, ...(condition === undefined ? [] : [condition]));
      out.push({
        index: r.index,
        route: 'return',
        level: r.level,
        path,
        refs,
        ...(condition === undefined ? {} : { condition }),
      });
    }

    for (const i of arrivals) {
      strokes.push(chevron({ x: xOf(i) - half(i) - CHEVRON_CLEAR, y: T }, 'right'));
    }

    // Off the line, right of everything on it.
    const offLine: Station[] = [];
    if (offStates.length > 0) {
      const lineRight = Math.max(MARGIN, ...rights, ...labels.map((l) => l.box.x + l.box.w));
      const left = line.length > 0 ? lineRight + OFF_GAP : MARGIN;
      labels.push(textLabel(OFF_LABEL, 'caps', left, T - REF_CLEAR - 16, measure));
      let ox = left;
      for (const s of offStates) {
        const w = textWidth(s, 'strong', measure);
        const cx = ox + Math.max(STATION, w) / 2;
        rects.push({ box: square({ x: cx, y: T }, STATION), fill: 'none', outline: 'rail' });
        const name = textLabel(s, 'strong', cx - w / 2, T + NAMES_DY, measure, {
          tone: 'secondary',
        });
        labels.push(name);
        offLine.push({ state: s, name: name.box, x: cx, initial: s === initial });
        ox += Math.max(STATION, w) + OFF_GAP;
      }
    }

    const size = extent({ strokes, rects, labels }, RAIL_WIDTH);
    return {
      geometry: {
        ...size,
        strokes,
        rects,
        labels,
        track: T,
        stations,
        offLine,
        transitions: out,
      },
      deficit,
    };
  }
}

/** The open stretches of [a, b] at least GAP away from its ends and from every vertical. */
function gaps(a: number, b: number, verticals: number[]): [number, number][] {
  const out: [number, number][] = [];
  let lo = a + GAP;
  for (const v of verticals) {
    if (v - GAP > lo) {
      out.push([lo, v - GAP]);
    }
    lo = Math.max(lo, v + GAP);
  }
  if (b - GAP > lo) {
    out.push([lo, b - GAP]);
  }
  return out;
}

const distance = ([lo, hi]: [number, number], x: number) => (x < lo ? lo - x : x > hi ? x - hi : 0);
