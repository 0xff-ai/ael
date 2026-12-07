// The dot motif: the sidemap's stripes (`unit` wide, `2 × unit` pitch, rows `gap` apart) and the
// dotted heading rule share these numbers, so the rule reads as a strip of the sidemap.
import type { CSSProperties } from 'react';

const DOTS = { unit: 2, gap: 2 } as const;

const ROW = `linear-gradient(90deg, currentColor ${DOTS.unit}px, transparent 0)`;
const TILE = `${DOTS.unit * 2}px ${DOTS.unit}px`;

/**
 * A two-row rule of paired square dots in `currentColor` (set the colour with a text class).
 * Every edge falls on a whole CSS pixel and the gradients have hard stops, so it stays crisp at
 * integer pixel ratios. The element must not set its own height or background.
 */
export const DOT_RULE: CSSProperties = {
  height: DOTS.unit * 2 + DOTS.gap,
  background: `${ROW} 0 0 / ${TILE} repeat-x, ${ROW} 0 ${DOTS.unit + DOTS.gap}px / ${TILE} repeat-x`,
};
