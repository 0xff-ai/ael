// The atlas viewport's arithmetic: the transform that opens a drawing and the one that fits it
// whole. Pure, so how a map opens can be checked without a browser.
import type { AtlasGeometry } from './elk';
import { MARGIN } from './elk';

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
/** The initial scale's floor on desktop viewports: fits whole maps down to 50% before cropping. */
export const DESKTOP_FIT_K = 0.5;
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

/**
 * The top rank's horizontal extent: the containers and nodes drawn at the drawing's highest
 * edge. Ranks sit at least a node and the layer gap apart, so the margin finds that one rank.
 */
function topRank(geometry: AtlasGeometry): { left: number; right: number } | undefined {
  const roots = geometry.nodes.filter((n) => n.parent === undefined);
  if (roots.length === 0) {
    return undefined;
  }
  const top = Math.min(...roots.map((n) => n.box.y));
  const rank = roots.filter((n) => n.box.y <= top + MARGIN);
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
