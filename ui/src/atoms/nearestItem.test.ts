import { describe, expect, it } from 'vitest';
import { nearestItem } from './nearestItem';

const row = (top: number, height = 24, left = 0, width = 200) => ({ top, left, width, height });
// Three rows with 20px gaps: 0-24, 44-68, 88-112.
const rows = [row(0), row(44), row(88)];

describe('nearestItem', () => {
  it.each<[string, number, number]>([
    ['inside a row', 50, 1],
    ['gap closer to upper row', 30, 0],
    ['gap closer to lower row', 40, 1],
    ['past top end', -30, 0],
    ['past bottom end', 500, 2],
    ['equidistant tie prefers earlier row', 34, 0],
  ])('vertical rows: %s (y=%i -> %i)', (_label, y, expected) => {
    expect(nearestItem(rows, { x: 10, y }, 'y')).toBe(expected);
  });

  it('prefers the row the pointer is inside over a nearer centre', () => {
    // A tall row 0-200 and a short row 210-220: at y 195 the short row's centre is nearer.
    expect(nearestItem([row(0, 200), row(210, 10)], { x: 10, y: 195 }, 'y')).toBe(0);
  });

  it('measures only along the axis on a strip, and in both on a grid', () => {
    const strip = [row(0, 24, 0, 40), row(0, 24, 48, 40)];
    expect(nearestItem(strip, { x: 45, y: 900 }, 'x')).toBe(1);
    const grid = [row(0, 40, 0, 40), row(0, 40, 100, 40), row(100, 40, 0, 40)];
    expect(nearestItem(grid, { x: 30, y: 85 }, 'xy')).toBe(2);
  });

  it('has nothing to light in an empty list', () => {
    expect(nearestItem([], { x: 0, y: 0 }, 'y')).toBe(-1);
  });
});
