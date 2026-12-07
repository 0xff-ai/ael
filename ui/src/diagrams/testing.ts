// Test support for the diagram layouts: deterministic measurers and the geometric properties
// every drawing must hold. Not imported by app code.
import { fixturePaths } from '../testing/live';
import { type Box, type Drawing, type Label, STROKE, type Stroke } from './geometry';
import type { Measure, TypeRole } from './measure';

// Per-character advance at each role's size for a "normal" face, roughly Inter/Geist Mono.
const ADVANCE: Record<TypeRole, number> = {
  strong: 7.2,
  body: 6.9,
  mono: 7.2,
  'mono-s': 6.6,
  note: 5.9,
  caps: 7.4,
};

const charMeasure =
  (scale: number): Measure =>
  (text, role) =>
    text.length * ADVANCE[role] * scale;

/** Narrow, normal and twice-normal faces: layouts must hold for all three. */
export const MEASURERS: readonly { name: string; measure: Measure }[] = [
  { name: 'narrow', measure: charMeasure(0.75) },
  { name: 'normal', measure: charMeasure(1) },
  { name: 'wide', measure: charMeasure(2) },
];

/** Every workspace graph in fixtures (the five workspaces and every scenario with one). */
export const GRAPH_WORKSPACES: readonly string[] = fixturePaths
  .filter((p) => p.endsWith('/graph.json'))
  .map((p) => p.slice(0, -'/graph.json'.length));

const EPS = 0.01;

/** Open boxes overlap: sharing an edge is not an overlap. */
export const boxesOverlap = (a: Box, b: Box): boolean =>
  a.x < b.x + b.w - EPS && b.x < a.x + a.w - EPS && a.y < b.y + b.h - EPS && b.y < a.y + a.h - EPS;

const labelName = (l: Label): string => {
  const c = l.content;
  const what =
    c.kind === 'ref' || c.kind === 'plate'
      ? `${c.key.kind}.${c.key.id}`
      : c.kind === 'stamp'
        ? c.text
        : c.lines.join(' / ');
  return `${c.kind} "${what}" @${l.box.x.toFixed(1)},${l.box.y.toFixed(1)} ${l.box.w.toFixed(1)}x${l.box.h}`;
};

/** Pairs of label boxes that overlap, described for a failure message. */
export function labelOverlaps(d: Pick<Drawing, 'labels'>): string[] {
  const out: string[] = [];
  d.labels.forEach((a, i) => {
    for (const b of d.labels.slice(i + 1)) {
      if (boxesOverlap(a.box, b.box)) out.push(`${labelName(a)} overlaps ${labelName(b)}`);
    }
  });
  return out;
}

// Liang-Barsky: does segment p->q pass through the open interior of `box`?
function segmentEntersBox(p: { x: number; y: number }, q: { x: number; y: number }, box: Box) {
  const dx = q.x - p.x;
  const dy = q.y - p.y;
  let t0 = 0;
  let t1 = 1;
  const clip = (den: number, num: number): boolean => {
    if (Math.abs(den) < 1e-9) return num > EPS;
    const t = num / den;
    if (den < 0) {
      if (t > t1) return false;
      if (t > t0) t0 = t;
    } else {
      if (t < t0) return false;
      if (t < t1) t1 = t;
    }
    return true;
  };
  const ok =
    clip(-dx, p.x - box.x - EPS) &&
    clip(dx, box.x + box.w - EPS - p.x) &&
    clip(-dy, p.y - box.y - EPS) &&
    clip(dy, box.y + box.h - EPS - p.y);
  return ok && t0 < t1;
}

const inflate = (b: Box, by: number): Box => ({
  x: b.x - by,
  y: b.y - by,
  w: b.w + 2 * by,
  h: b.h + 2 * by,
});

/** Strokes (as 1.5px bands with square caps) that pass through a label box. */
export function strokeCrossings(d: Pick<Drawing, 'labels' | 'strokes'>): string[] {
  const out: string[] = [];
  const crosses = (s: Stroke, box: Box) =>
    s.some((p, i) => {
      const q = s[i + 1];
      return q !== undefined && segmentEntersBox(p, q, inflate(box, STROKE / 2));
    });
  d.strokes.forEach((s, i) => {
    for (const l of d.labels) {
      if (crosses(s, l.box)) {
        out.push(`stroke ${i} ${JSON.stringify(s.map((p) => [p.x, p.y]))} crosses ${labelName(l)}`);
      }
    }
  });
  return out;
}

/** Anything drawn outside [0, width] x [0, height]. */
export function outOfBounds(d: Drawing): string[] {
  const out: string[] = [];
  const inside = (x: number, y: number) =>
    x >= -EPS - STROKE && y >= -EPS - STROKE && x <= d.width + EPS && y <= d.height + EPS;
  for (const l of d.labels) {
    if (!inside(l.box.x, l.box.y) || !inside(l.box.x + l.box.w, l.box.y + l.box.h)) {
      out.push(`${labelName(l)} outside ${d.width}x${d.height}`);
    }
  }
  for (const s of d.strokes) {
    for (const p of s) if (!inside(p.x, p.y)) out.push(`stroke point ${p.x},${p.y} outside`);
  }
  return out;
}

/** Count of each string in a list. */
export const tally = (items: readonly string[]): Map<string, number> => {
  const m = new Map<string, number>();
  for (const i of items) m.set(i, (m.get(i) ?? 0) + 1);
  return m;
};
