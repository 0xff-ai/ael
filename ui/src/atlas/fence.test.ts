import { describe, expect, it } from 'vitest';
import { outlineOf } from './fence';

describe('outlineOf', () => {
  const left = { x: 0, y: 0, w: 100, h: 40 };

  it('rings boxes near each other as one, and boxes farther apart each on its own', () => {
    expect(outlineOf([left, { ...left, x: 108 }], 4)).toHaveLength(1);
    expect(outlineOf([left, { ...left, x: 140 }], 4)).toHaveLength(2);
    expect(outlineOf([], 4)).toEqual([]);
  });

  it('follows the boxes round their corners, and ends where it began', () => {
    const [ring = []] = outlineOf([left, { x: 0, y: 48, w: 40, h: 40 }], 4);
    expect(ring.at(-1)).toEqual(ring[0]);
    // Two boxes of different widths, one under the other: an L.
    expect(new Set(ring.map(({ x, y }) => `${x},${y}`)).size).toBe(6);
  });
});
