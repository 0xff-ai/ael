import { describe, expect, it } from 'vitest';
import type { AtlasGeometry } from './elk';
import { initialView, LEGIBLE_K } from './view';

const node = (key: string, x: number, y: number, w = 180, h = 34) => ({
  key,
  box: { x, y, w, h },
  side: false,
});

/** A phone's viewport: far narrower than a whole system map. */
const PHONE = { x: 0, y: 0, w: 390, h: 844 };

const drawing = (nodes: AtlasGeometry['nodes'], width = 1600): AtlasGeometry => ({
  width,
  height: 2400,
  nodes,
  edges: [],
});

describe('the view a drawing opens at', () => {
  it('a wide drawing opens on its top rank, not on its empty left edge', () => {
    // As SQLite's map opens on a phone: wider than the screen, its roots high and to the right.
    const g = drawing([node('core', 900, 8), node('left', 100, 400), node('right', 1300, 400)]);
    const view = initialView(g, PHONE);
    expect(view.k).toBe(LEGIBLE_K);
    expect(view.x).toBeLessThan(0);
    // The top rank's centre (990) lands at the viewport's centre.
    expect(view.x + 990 * LEGIBLE_K).toBeCloseTo(PHONE.w / 2, 6);
  });

  it('never pans past a drawing whose top rank sits at its edge', () => {
    const g = drawing([node('edge', 1400, 8)]);
    const view = initialView(g, PHONE);
    // Centring would show past the drawing: its right edge rests on the viewport's.
    expect(view.x + g.width * LEGIBLE_K).toBeCloseTo(PHONE.w, 6);

    const left = initialView(drawing([node('edge', 8, 8)]), PHONE);
    expect(left.x).toBe(0);
  });

  it('centres horizontally where the drawing fits, and opens from its top', () => {
    const g = drawing([node('narrow', 0, 8, 300)], 300);
    const view = initialView(g, PHONE);
    expect(view.x).toBeCloseTo((PHONE.w - 300 * LEGIBLE_K) / 2, 6);
    expect(view.y).toBe(0);
  });
});
