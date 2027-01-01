// The fences around the boxes that something must not use. Pure: the same boxes give the same fences.
import type { Box, Point } from '../diagrams/geometry';
import { simplify } from './elk';

const ordered = (values: Iterable<number>): number[] =>
  Array.from(new Set(values)).sort((a, b) => a - b);

/**
 * The outline of `boxes` taken together, each grown by `grow`: boxes twice that apart share one
 * outline, and a box left out among them is ringed too. One closed run of corners each.
 */
export function outlineOf(boxes: readonly Box[], grow: number): Point[][] {
  const grown = boxes.map(({ x, y, w, h }) => ({
    left: x - grow,
    top: y - grow,
    right: x + w + grow,
    bottom: y + h + grow,
  }));
  const xs = ordered(grown.flatMap(({ left, right }) => [left, right]));
  const ys = ordered(grown.flatMap(({ top, bottom }) => [top, bottom]));
  const inside = (col: number, row: number): boolean => {
    const x = xs[col];
    const y = ys[row];
    return (
      x !== undefined &&
      y !== undefined &&
      grown.some(({ left, right, top, bottom }) => left <= x && x < right && top <= y && y < bottom)
    );
  };
  // Each edge between a covered cell and a free one, walked with the covered cell on its right.
  const next = new Map<string, Point[]>();
  const edge = (fromX: number, fromY: number, toX: number, toY: number) => {
    const start = `${xs[fromX]},${ys[fromY]}`;
    const end = { x: xs[toX] ?? 0, y: ys[toY] ?? 0 };
    next.set(start, [...(next.get(start) ?? []), end]);
  };
  for (let row = 0; row < ys.length; row++) {
    for (let col = 0; col < xs.length; col++) {
      if (!inside(col, row)) {
        continue;
      }
      if (!inside(col, row - 1)) {
        edge(col, row, col + 1, row);
      }
      if (!inside(col + 1, row)) {
        edge(col + 1, row, col + 1, row + 1);
      }
      if (!inside(col, row + 1)) {
        edge(col + 1, row + 1, col, row + 1);
      }
      if (!inside(col - 1, row)) {
        edge(col, row + 1, col, row);
      }
    }
  }
  const out: Point[][] = [];
  for (const [start] of next) {
    const [x = 0, y = 0] = start.split(',').map(Number);
    const loop: Point[] = [{ x, y }];
    for (let at = start; ; ) {
      const end = next.get(at)?.shift();
      if (end === undefined) {
        break;
      }
      loop.push(end);
      at = `${end.x},${end.y}`;
      if (at === start) {
        break;
      }
    }
    if (loop.length > 2) {
      out.push(simplify(loop));
    }
  }
  return out;
}
