import { describe, expect, it } from 'vitest';
import { nearestItem } from './nearestItem';

const row = (top: number, height = 24, left = 0, width = 200) => ({ top, left, width, height });
// Three rows with 20px gaps: 0-24, 44-68, 88-112.
const rows = [row(0), row(44), row(88)];

describe('nearestItem', () => {
  it('lights the row the pointer is inside', () => {
    expect(nearestItem(rows, { x: 10, y: 50 }, 'y')).toBe(1);
  });

  it('lights the nearest row from a gap, so the highlight never drops out between rows', () => {
    expect(nearestItem(rows, { x: 10, y: 30 }, 'y')).toBe(0);
    expect(nearestItem(rows, { x: 10, y: 40 }, 'y')).toBe(1);
  });

  it('lights the end rows from past either end', () => {
    expect(nearestItem(rows, { x: 10, y: -30 }, 'y')).toBe(0);
    expect(nearestItem(rows, { x: 10, y: 500 }, 'y')).toBe(2);
  });

  it('keeps the first of two rows at the same distance', () => {
    expect(nearestItem(rows, { x: 10, y: 34 }, 'y')).toBe(0);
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
