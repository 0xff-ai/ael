// Test support for the diagram layouts: deterministic measurers and the geometric properties
// every drawing must hold. Not imported by app code.
import type { Box, Drawing, Label, Stroke } from './geometry';
import { STROKE } from './geometry';
import type { Measure, TypeRole } from './measure';

// Per-character advance at each role's size for a "normal" face, roughly Inter/Geist Mono.
const ADVANCE: Record<TypeRole, number> = {
  strong: 7.2,
  body: 6.9,
  label: 6.4,
  mono: 7.2,
  'mono-s': 6.6,
  note: 5.9,
  section: 7.4,
};

export const charMeasure =
  (scale: number): Measure =>
  (text, role) =>
    text.length * ADVANCE[role] * scale;

/** Narrow, normal and twice-normal faces: layouts must hold for all three. */
export const MEASURERS: readonly { name: string; measure: Measure }[] = [
  { name: 'narrow', measure: charMeasure(0.75) },
  { name: 'normal', measure: charMeasure(1) },
  { name: 'wide', measure: charMeasure(2) },
];

const EPS = 0.01;

/** Open boxes overlap: sharing an edge is not an overlap. */
export const boxesOverlap = (a: Box, b: Box): boolean =>
  a.x < b.x + b.w - EPS && b.x < a.x + a.w - EPS && a.y < b.y + b.h - EPS && b.y < a.y + a.h - EPS;

const labelName = (label: Label): string => {
  const content = label.content;
  const what =
    content.kind === 'ref' || content.kind === 'plate'
      ? `${content.key.kind}.${content.key.id}`
      : content.lines.join(' / ');
  return `${content.kind} "${what}" @${label.box.x.toFixed(1)},${label.box.y.toFixed(1)} ${label.box.w.toFixed(1)}x${label.box.h}`;
};

/** Pairs of label boxes that overlap, described for a failure message. */
export function labelOverlaps(drawing: Pick<Drawing, 'labels'>): string[] {
  const out: string[] = [];
  drawing.labels.forEach((label, i) => {
    for (const laterLabel of drawing.labels.slice(i + 1)) {
      if (boxesOverlap(label.box, laterLabel.box)) {
        out.push(`${labelName(label)} overlaps ${labelName(laterLabel)}`);
      }
    }
  });
  return out;
}

// Liang-Barsky: does segment start->end pass through the open interior of `box`?
function segmentEntersBox(
  start: { x: number; y: number },
  end: { x: number; y: number },
  box: Box,
) {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  let t0 = 0;
  let t1 = 1;
  const clip = (den: number, num: number): boolean => {
    if (Math.abs(den) < 1e-9) {
      return num > EPS;
    }
    const paramAtBoundary = num / den;
    if (den < 0) {
      if (paramAtBoundary > t1) {
        return false;
      }
      if (paramAtBoundary > t0) {
        t0 = paramAtBoundary;
      }
    } else {
      if (paramAtBoundary < t0) {
        return false;
      }
      if (paramAtBoundary < t1) {
        t1 = paramAtBoundary;
      }
    }
    return true;
  };
  const ok =
    clip(-dx, start.x - box.x - EPS) &&
    clip(dx, box.x + box.w - EPS - start.x) &&
    clip(-dy, start.y - box.y - EPS) &&
    clip(dy, box.y + box.h - EPS - start.y);
  return ok && t0 < t1;
}

const inflate = (box: Box, by: number): Box => ({
  x: box.x - by,
  y: box.y - by,
  w: box.w + 2 * by,
  h: box.h + 2 * by,
});

/** Strokes (as 1.5px bands with square caps) that pass through a label box. */
export function strokeCrossings(drawing: Pick<Drawing, 'labels' | 'strokes'>): string[] {
  const out: string[] = [];
  const crosses = (stroke: Stroke, box: Box) =>
    stroke.some((point, i) => {
      const nextPoint = stroke[i + 1];
      return (
        nextPoint !== undefined && segmentEntersBox(point, nextPoint, inflate(box, STROKE / 2))
      );
    });
  drawing.strokes.forEach((stroke, i) => {
    for (const label of drawing.labels) {
      if (crosses(stroke, label.box)) {
        out.push(
          `stroke ${i} ${JSON.stringify(stroke.map((p) => [p.x, p.y]))} crosses ${labelName(label)}`,
        );
      }
    }
  });
  return out;
}

/** Anything drawn outside [0, width] x [0, height]. */
export function outOfBounds(drawing: Drawing): string[] {
  const out: string[] = [];
  const inside = (x: number, y: number) =>
    x >= -EPS - STROKE &&
    y >= -EPS - STROKE &&
    x <= drawing.width + EPS &&
    y <= drawing.height + EPS;
  for (const label of drawing.labels) {
    if (
      !inside(label.box.x, label.box.y) ||
      !inside(label.box.x + label.box.w, label.box.y + label.box.h)
    ) {
      out.push(`${labelName(label)} outside ${drawing.width}x${drawing.height}`);
    }
  }
  for (const stroke of drawing.strokes) {
    for (const point of stroke) {
      if (!inside(point.x, point.y)) {
        out.push(`stroke point ${point.x},${point.y} outside`);
      }
    }
  }
  return out;
}

/** Count of each string in a list. */
export const tally = (items: readonly string[]): Map<string, number> => {
  const counts = new Map<string, number>();
  for (const text of items) {
    counts.set(text, (counts.get(text) ?? 0) + 1);
  }
  return counts;
};
