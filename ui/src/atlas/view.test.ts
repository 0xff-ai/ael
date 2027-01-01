import { describe, expect, it } from 'vitest';
import type { AtlasGeometry } from './elk';
import { DESKTOP_FIT_K, fitView, initialView, LEGIBLE_K, SYSTEM_K, toggledView } from './view';

const node = (key: string, x: number, y: number, w = 180, h = 34) => ({
  key,
  box: { x, y, w, h },
  side: false,
});

/** A phone's viewport: far narrower than a whole system map. */
const PHONE = { x: 0, y: 0, w: 390, h: 844 };
/** A desktop canvas between the Explorer and docked `.ael` panes, below the floating toolbar. */
const DESKTOP = { x: 0, y: 96, w: 644, h: 728 };

const drawing = (nodes: AtlasGeometry['nodes'], width = 1600, height = 2400): AtlasGeometry => ({
  width,
  height,
  nodes,
  edges: [],
});

describe('the view a drawing opens at', () => {
  it('a wide drawing opens on its top rank, not on its empty left edge', () => {
    // As SQLite's map opens on a phone: wider than the screen, its roots high and to the right.
    const geometry = drawing([
      node('core', 900, 8),
      node('left', 100, 400),
      node('right', 1300, 400),
    ]);
    const view = initialView(geometry, PHONE);
    expect(view.k).toBe(LEGIBLE_K);
    expect(view.x).toBeLessThan(0);
    // The top rank's centre (990) lands at the viewport's centre.
    expect(view.x + 990 * LEGIBLE_K).toBeCloseTo(PHONE.w / 2, 6);
  });

  it('never pans past a drawing whose top rank sits at its edge', () => {
    const geometry = drawing([node('edge', 1400, 8)]);
    const view = initialView(geometry, PHONE);
    // Centring would show past the drawing: its right edge rests on the viewport's.
    expect(view.x + geometry.width * LEGIBLE_K).toBeCloseTo(PHONE.w, 6);

    const left = initialView(drawing([node('edge', 8, 8)]), PHONE);
    expect(left.x).toBe(0);
  });

  it('centres horizontally where the drawing fits, and opens from its top', () => {
    const geometry = drawing([node('narrow', 0, 8, 300)], 300);
    const view = initialView(geometry, PHONE);
    expect(view.x).toBeCloseTo((PHONE.w - 300 * LEGIBLE_K) / 2, 6);
    expect(view.y).toBe(0);
  });

  it('fits a typical desktop system map whole instead of clipping at the phone floor', () => {
    const geometry = drawing([node('left', 16, 16), node('right', 1032, 16)], 1228, 406);
    const view = initialView(geometry, DESKTOP, DESKTOP_FIT_K);
    const fitted = fitView(geometry, DESKTOP);
    expect(view.k).toBeCloseTo(fitted.k, 6);
    expect(view.k).toBeGreaterThan(DESKTOP_FIT_K);
    expect(view.k).toBeLessThan(LEGIBLE_K);
    // Both edges stay within the desktop canvas, anchored in the upper third below the toolbar.
    expect(view.x).toBeCloseTo(0, 6);
    expect(view.x + geometry.width * view.k).toBeCloseTo(DESKTOP.w, 6);
    expect(view.y).toBeGreaterThan(DESKTOP.y);
    expect(view.y).toBeLessThan(DESKTOP.y + (DESKTOP.h - geometry.height * view.k) / 2);
  });
});

describe('the view after a container opens in place', () => {
  const closed = drawing([node('core', 900, 40), node('other', 100, 40)], 1100, 300);
  const open = (width: number, height: number): AtlasGeometry =>
    drawing(
      [
        {
          key: 'core',
          box: { x: 1200, y: 40, w: 400, h: 500 },
          label: { x: 1200, y: 28, w: 160, h: 24 },
          side: false,
        },
        node('inner', 1240, 100),
        node('other', 100, 40),
      ],
      width,
      height,
    );
  const area = { x: 0, y: 0, w: 1000, h: 800 };

  it('keeps the container near its place where the whole drawing does not fit', () => {
    const view = { x: 0, y: 0, k: 0.9, smooth: false };
    const geometry = open(2400, 1600);
    const next = toggledView({ geometry: closed, view }, geometry, area, SYSTEM_K);
    expect(next.k).toBe(0.9);
    const left = next.x + 1200 * next.k;
    expect(left).toBeGreaterThanOrEqual(0);
    expect(left + 400 * next.k).toBeLessThanOrEqual(area.w);
    // No gap at an edge the drawing runs past.
    expect(next.x).toBeLessThanOrEqual(0);
    expect(next.x + geometry.width * next.k).toBeGreaterThanOrEqual(area.w);
  });

  it('shows a drawing that fits whole, as any other', () => {
    const geometry = open(1620, 800);
    const roomy = { ...area, w: 1700, h: 900 };
    const view = { x: 0, y: 0, k: 1, smooth: false };
    const next = toggledView({ geometry: closed, view }, geometry, roomy, SYSTEM_K);
    expect(next).toEqual(initialView(geometry, roomy, SYSTEM_K));
  });
});
