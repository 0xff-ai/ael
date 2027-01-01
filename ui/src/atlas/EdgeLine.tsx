// How a relation is drawn: its stroke, its dash, and the glyph at each end. The map and its key draw
// with these.
import { clsx } from 'clsx';
import type { Point } from '../diagrams/geometry';
import { STROKE } from '../diagrams/geometry';
import type { AtlasRel } from './projection';

/** Dash per relation (SVG `stroke-dasharray`); absent: solid. */
const DASH: Partial<Record<AtlasRel, string>> = {
  implements: '1.5 3',
  exposed_on: '1.5 3',
};

type EndMark = 'arrow' | 'triangle' | 'socket';

/** The glyph at each end: `[at src, at dst]`. */
const ENDS: Record<AtlasRel, [EndMark | undefined, EndMark | undefined]> = {
  uses: [undefined, 'arrow'],
  implements: [undefined, 'triangle'],
  uses_interface: [undefined, 'socket'],
  calls: [undefined, 'arrow'],
  // Reading flows from the state into the operation.
  reads: ['arrow', undefined],
  writes: [undefined, 'arrow'],
  exposed_on: [undefined, 'triangle'],
};

export const REL_LABEL: Record<AtlasRel, string> = {
  uses: 'uses',
  implements: 'implements',
  uses_interface: 'uses interface',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  exposed_on: 'exposed on',
};

/** Converts an orthogonal polyline into a smooth SVG path with `radius` px rounded corners. */
function roundedOrthoPath(points: readonly Point[], radius = 6): string {
  const [first, second] = points;
  if (first === undefined) {
    return '';
  }
  if (points.length === 2 && second !== undefined) {
    return `M ${first.x} ${first.y} L ${second.x} ${second.y}`;
  }
  let path = `M ${first.x} ${first.y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const prev = points[i - 1];
    const curr = points[i];
    const next = points[i + 1];
    if (prev === undefined || curr === undefined || next === undefined) {
      continue;
    }
    const inLength = Math.hypot(curr.x - prev.x, curr.y - prev.y);
    const outLength = Math.hypot(next.x - curr.x, next.y - curr.y);
    const cornerRadius = Math.min(radius, inLength / 2, outLength / 2);
    if (cornerRadius < 0.5) {
      path += ` L ${curr.x} ${curr.y}`;
      continue;
    }
    const beforeX = curr.x - ((curr.x - prev.x) / inLength) * cornerRadius;
    const beforeY = curr.y - ((curr.y - prev.y) / inLength) * cornerRadius;
    const afterX = curr.x + ((next.x - curr.x) / outLength) * cornerRadius;
    const afterY = curr.y + ((next.y - curr.y) / outLength) * cornerRadius;
    path += ` L ${beforeX} ${beforeY} Q ${curr.x} ${curr.y} ${afterX} ${afterY}`;
  }
  const last = points.at(-1);
  if (last !== undefined) {
    path += ` L ${last.x} ${last.y}`;
  }
  return path;
}

const STROKE_CLASS = {
  ink: 'stroke-ink',
  inkMuted: 'stroke-ink/60',
  rail: 'stroke-rail',
  railQuiet: 'stroke-rail/55',
};
const FILL_CLASS = {
  ink: 'fill-ink',
  inkMuted: 'fill-ink/60',
  rail: 'fill-rail',
  railQuiet: 'fill-rail/55',
};
export type EdgePaint = keyof typeof STROKE_CLASS;

export function EdgeLine({
  points,
  rel,
  paint,
  width = STROKE,
}: {
  points: readonly Point[];
  rel: AtlasRel;
  paint: EdgePaint;
  width?: number;
}) {
  const [atSrc, atDst] = ENDS[rel];
  // The line's two ends, each with the point it leaves towards.
  const [first, second, before, last] = [points[0], points[1], points.at(-2), points.at(-1)];
  if (first === undefined || second === undefined || before === undefined || last === undefined) {
    return null;
  }
  return (
    <>
      <path
        d={roundedOrthoPath(points)}
        className={clsx('fill-none', STROKE_CLASS[paint])}
        strokeWidth={width}
        strokeDasharray={DASH[rel]}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {atSrc !== undefined && <End mark={atSrc} tip={first} from={second} paint={paint} />}
      {atDst !== undefined && <End mark={atDst} tip={last} from={before} paint={paint} />}
    </>
  );
}

/** An end glyph at `tip`, oriented along the segment arriving from `from`. */
function End({
  mark,
  tip,
  from,
  paint,
}: {
  mark: EndMark;
  tip: Point;
  from: Point;
  paint: EdgePaint;
}) {
  const len = Math.hypot(tip.x - from.x, tip.y - from.y) || 1;
  const ux = (tip.x - from.x) / len;
  const uy = (tip.y - from.y) / len;
  // Back along the segment by `back`, then across it by `across`.
  const at = (back: number, across: number) =>
    `${tip.x - ux * back - uy * across},${tip.y - uy * back + ux * across}`;
  const stroke = STROKE_CLASS[paint];
  switch (mark) {
    case 'arrow':
      return (
        <polygon
          points={`${at(0, 0)} ${at(7, 3.5)} ${at(7, -3.5)}`}
          className={FILL_CLASS[paint]}
        />
      );
    case 'triangle':
      return (
        <polygon
          points={`${at(0, 0)} ${at(8, 4.5)} ${at(8, -4.5)}`}
          className={clsx('fill-ground', stroke)}
          strokeWidth={STROKE}
        />
      );
    case 'socket':
      return (
        <polyline
          points={`${at(6, 4)} ${at(2, 4)} ${at(2, -4)} ${at(6, -4)}`}
          className={clsx('fill-none', stroke)}
          strokeWidth={STROKE}
        />
      );
  }
}
