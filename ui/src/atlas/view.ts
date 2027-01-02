// The atlas viewport's arithmetic: the transform that opens a drawing and the one that fits it
// whole. Pure, so how a map opens can be checked without a browser.

import type { Box } from '../diagrams/geometry';
import type { AtlasGeometry } from './elk';

export interface View {
  x: number;
  y: number;
  k: number;
  /** Eased in (a button, a fit, a reveal) rather than following a wheel or a drag. */
  smooth: boolean;
}

export type Area = { x: number; y: number; w: number; h: number };

export const MIN_K = 0.2;
export const MAX_K = 2.5;
/** The initial scale's floor on compact/phone viewports: 13px titles render at 12px or more. */
export const LEGIBLE_K = 12 / 13;
/** A scoped level's floor on desktop viewports: fits whole interiors down to 50% before cropping. */
export const DESKTOP_FIT_K = 0.5;
/** The system level's floor on desktop viewports: past it the map runs over its pane. */
export const SYSTEM_K = 0.8;
/** Share of spare vertical space placed above a fitted drawing (optical upper-center). */
const VERTICAL_BIAS = 0.25;

export const clampK = (k: number) => Math.min(MAX_K, Math.max(MIN_K, k));

/** The whole drawing framed in `area`, never above 1:1. */
export function fitView(geometry: AtlasGeometry, area: Area): View {
  const scale = clampK(Math.min(1, area.w / geometry.width, area.h / geometry.height));
  return {
    k: scale,
    x: area.x + (area.w - geometry.width * scale) / 2,
    y: area.y + Math.max(0, (area.h - geometry.height * scale) * VERTICAL_BIAS),
    smooth: true,
  };
}

/** Boxes whose tops differ by less stand in one rank. */
const SAME_RANK = 8;

/**
 * The top rank's horizontal extent: the containers and nodes drawn at the drawing's highest
 * edge. Ranks stand further apart than `SAME_RANK`, so it finds that one rank.
 */
function topRank(geometry: AtlasGeometry): { left: number; right: number } | undefined {
  const roots = geometry.nodes.filter((n) => n.parent === undefined);
  if (roots.length === 0) {
    return undefined;
  }
  const top = Math.min(...roots.map((n) => n.box.y));
  const rank = roots.filter((n) => n.box.y <= top + SAME_RANK);
  return {
    left: Math.min(...rank.map((n) => n.box.x)),
    right: Math.max(...rank.map((n) => n.box.x + n.box.w)),
  };
}

/**
 * Where a drawing opens: fitted when that stays at or above `floor`, else at `floor` from its
 * top. Along an axis it overflows, it opens on the top rank's centre (the drawing's primary
 * content, not its empty left edge), clamped so its edges stay off screen; along one that fits,
 * the drawing is centred horizontally and anchored near the upper third vertically.
 */
export function initialView(geometry: AtlasGeometry, area: Area, floor = LEGIBLE_K): View {
  const fitted = fitView(geometry, area);
  if (fitted.k >= floor) {
    return fitted;
  }
  const scale = floor;
  const w = geometry.width * scale;
  const h = geometry.height * scale;
  const rank = topRank(geometry);
  const top = rank === undefined ? geometry.width / 2 : (rank.left + rank.right) / 2;
  const centre = area.x + area.w / 2 - top * scale;
  return {
    k: scale,
    x:
      w <= area.w
        ? area.x + (area.w - w) / 2
        : Math.min(area.x, Math.max(area.x + area.w - w, centre)),
    y: h <= area.h ? area.y + (area.h - h) * VERTICAL_BIAS : area.y,
    smooth: true,
  };
}

/** Around a container opened or closed in place. */
const ROOM = 20;

/** The box the reader opened or closed: a container in one drawing and a card in the other. */
function toggled(
  previous: AtlasGeometry,
  next: AtlasGeometry,
): { before: Box; after: Box } | undefined {
  const before = new Map(previous.nodes.map((node) => [node.key, node]));
  for (const { key, box, label } of next.nodes) {
    const was = before.get(key);
    if (was !== undefined && (was.label === undefined) !== (label === undefined)) {
      return { before: was.box, after: box };
    }
  }
  return undefined;
}

/**
 * Where a drawing opens after a container in it opened or closed: as any other where it stands whole
 * at `floor` or above, else with that container where the reader had it, moved the least that shows
 * it from its top, and with no gap at an edge the drawing runs past.
 */
export function toggledView(
  { geometry: previous, view }: { geometry: AtlasGeometry; view: View },
  geometry: AtlasGeometry,
  area: Area,
  floor: number,
): View {
  const moved = toggled(previous, geometry);
  const opened = initialView(geometry, area, floor);
  if (moved === undefined || fitView(geometry, area).k >= floor) {
    return opened;
  }
  const { before, after } = moved;
  const k = Math.min(1, Math.max(floor, view.k));
  /** `at` moved the least that keeps `size` inside the area's span, or shows its start. */
  const into = (at: number, size: number, start: number, room: number) =>
    Math.max(start + ROOM, Math.min(at, start + room - ROOM - size));
  const x = into(
    view.x + (before.x + before.w / 2) * view.k - (after.w * k) / 2,
    after.w * k,
    area.x,
    area.w,
  );
  const y = into(view.y + before.y * view.k, after.h * k, area.y, area.h);
  /** Along one axis, no gap at an edge the drawing runs past; one that fits stands at `rest`. */
  const held = (at: number, size: number, start: number, room: number, rest: number) =>
    size <= room ? rest : Math.min(start, Math.max(start + room - size, at));
  const w = geometry.width * k;
  const h = geometry.height * k;
  return {
    k,
    x: held(x - after.x * k, w, area.x, area.w, area.x + (area.w - w) / 2),
    y: held(y - after.y * k, h, area.y, area.h, area.y),
    smooth: false,
  };
}
