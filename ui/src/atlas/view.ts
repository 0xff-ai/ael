// The atlas viewport's arithmetic: the transform that opens a drawing and the one that fits it
// whole. Pure, so how a map opens can be checked without a browser.
import { type AtlasGeometry, MARGIN } from './elk';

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
/** The initial scale's floor: 13px titles render at 12px or more. */
export const LEGIBLE_K = 12 / 13;

export const clampK = (k: number) => Math.min(MAX_K, Math.max(MIN_K, k));

/** The whole drawing centred in `area`, never above 1:1. */
export function fitView(g: AtlasGeometry, a: Area): View {
  const k = clampK(Math.min(1, a.w / g.width, a.h / g.height));
  return {
    k,
    x: a.x + (a.w - g.width * k) / 2,
    y: a.y + Math.max(0, (a.h - g.height * k) / 2),
    smooth: true,
  };
}

/**
 * The top rank's horizontal extent: the containers and nodes drawn at the drawing's highest
 * edge. Ranks sit at least a node and the layer gap apart, so the margin finds that one rank.
 */
function topRank(g: AtlasGeometry): { left: number; right: number } | undefined {
  const roots = g.nodes.filter((n) => n.parent === undefined);
  if (roots.length === 0) return undefined;
  const top = Math.min(...roots.map((n) => n.box.y));
  const rank = roots.filter((n) => n.box.y <= top + MARGIN);
  return {
    left: Math.min(...rank.map((n) => n.box.x)),
    right: Math.max(...rank.map((n) => n.box.x + n.box.w)),
  };
}

/**
 * Where a drawing opens: fitted when that keeps its titles legible, else at the legible floor
 * from its top. Along an axis it overflows, a phone opens on the top rank's centre (the
 * drawing's primary content, not its empty left edge), clamped so its edges stay off screen;
 * along one that fits, the drawing is centred.
 */
export function initialView(g: AtlasGeometry, a: Area): View {
  const fitted = fitView(g, a);
  if (fitted.k >= LEGIBLE_K) return fitted;
  const k = LEGIBLE_K;
  const w = g.width * k;
  const h = g.height * k;
  const rank = topRank(g);
  const top = rank === undefined ? g.width / 2 : (rank.left + rank.right) / 2;
  const centre = a.x + a.w / 2 - top * k;
  return {
    k,
    x: w <= a.w ? a.x + (a.w - w) / 2 : Math.min(a.x, Math.max(a.x + a.w - w, centre)),
    y: h <= a.h ? a.y + (a.h - h) / 2 : a.y,
    smooth: true,
  };
}
