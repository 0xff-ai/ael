// Sidemap geometry in CSS pixels, independent of the canvas that draws it: one row per entity in
// the Explorer's order, each section a gap apart, so the map is the document's own outline. Rows
// step down a ladder of sizes until the whole document fits the column, so it never scrolls on
// a real spec and stays a map on a huge one. A row leads with its facet colour; its bar reads as
// a line of the document, its length the entity's edges against the graph's busiest entity (from
// a floor, so a leaf is still a line), so hubs read at a glance whatever the graph's scale. Hit
// testing reads the same layout the drawing uses.
import type { EntityKind } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';

export const SIDEMAP = {
  /** Space above the first row and below the last. */
  top: 12,
  /** Left edge of the lane, and the space kept clear on its right. */
  inset: 9,
  right: 7,
  /** The facet-coloured lead mark, then a gap before the bar. */
  lead: 3,
  leadGap: 2,
  /** The share of the lane the least connected entity's bar still spans. */
  floor: 0.28,
} as const;

/** Row height, gap between rows, gap between sections: largest first. */
export const LADDER = [
  { row: 4, gap: 2, groupGap: 10 },
  { row: 3, gap: 2, groupGap: 8 },
  { row: 3, gap: 1, groupGap: 6 },
  { row: 2, gap: 1, groupGap: 5 },
  { row: 2, gap: 0, groupGap: 4 },
  { row: 1, gap: 1, groupGap: 3 },
  { row: 1, gap: 0, groupGap: 2 },
] as const;

type Rung = (typeof LADDER)[number];

interface SidemapRow {
  key: string;
  kind: EntityKind;
  /** Top of the row. */
  y: number;
  /** Bar length after the lead mark, in whole pixels. */
  bar: number;
}

export interface SidemapLayout {
  rows: SidemapRow[];
  rung: Rung;
  width: number;
  height: number;
}

const edgesOf = (detail: ShowEntityDetail): number =>
  (detail.incoming?.length ?? 0) + (detail.outgoing?.length ?? 0);

/** The room a bar has after the lead mark. */
export const barRoom = (width: number): number =>
  width - SIDEMAP.inset - SIDEMAP.right - SIDEMAP.lead - SIDEMAP.leadGap;

/** The rows at one rung; `height` is what they need. */
function place(
  groups: readonly (readonly ShowEntityDetail[])[],
  rung: Rung,
  width: number,
): SidemapLayout {
  const room = barRoom(width);
  const busiest = Math.max(1, ...groups.flatMap((g) => g.map(edgesOf)));
  const rows: SidemapRow[] = [];
  let y = SIDEMAP.top;
  for (const group of groups) {
    if (group.length === 0) {
      continue;
    }
    if (rows.length > 0) {
      y += rung.groupGap - rung.gap;
    }
    for (const detail of group) {
      const share = SIDEMAP.floor + (1 - SIDEMAP.floor) * (edgesOf(detail) / busiest);
      rows.push({
        key: keyOf(detail.entity.key),
        kind: detail.entity.key.kind,
        y,
        bar: Math.round(share * room),
      });
      y += rung.row + rung.gap;
    }
  }
  const last = rows.at(-1);
  return { rows, rung, width, height: (last === undefined ? 0 : last.y + rung.row) + SIDEMAP.top };
}

/**
 * The largest rung whose rows fit `height`; the smallest when none does (the column then
 * scrolls). `groups` are the Explorer's sections as entity runs, in reading order.
 */
export function sidemapLayout(
  groups: readonly (readonly ShowEntityDetail[])[],
  { width, height }: { width: number; height: number },
): SidemapLayout {
  let fit = place(groups, LADDER[LADDER.length - 1] ?? LADDER[0], width);
  for (const rung of LADDER) {
    const layout = place(groups, rung, width);
    if (layout.height <= height) {
      return layout;
    }
    fit = layout;
  }
  return fit;
}

/**
 * The row nearest `y` within half a row pitch (a little more on the smallest rungs, so a 1px
 * row is still a target); nothing in the space between sections.
 */
export function rowAt(layout: SidemapLayout, y: number): SidemapRow | undefined {
  const { rows, rung } = layout;
  const reach = Math.max((rung.row + rung.gap) / 2 + 0.5, 2);
  let lo = 0;
  let hi = rows.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const row = rows[mid];
    if (row !== undefined && row.y + rung.row / 2 < y) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  let best: SidemapRow | undefined;
  for (const candidate of [rows[lo - 1], rows[lo]]) {
    if (candidate === undefined) {
      continue;
    }
    const distance = Math.abs(candidate.y + rung.row / 2 - y);
    if (
      distance <= reach &&
      (best === undefined || distance < Math.abs(best.y + rung.row / 2 - y))
    ) {
      best = candidate;
    }
  }
  return best;
}

/** The band from the first to the last row on screen, or nothing when none is. */
export function viewportBand(
  layout: SidemapLayout,
  here: ReadonlySet<string>,
): { top: number; bottom: number } | undefined {
  let top = Number.POSITIVE_INFINITY;
  let bottom = Number.NEGATIVE_INFINITY;
  for (const row of layout.rows) {
    if (!here.has(row.key)) {
      continue;
    }
    top = Math.min(top, row.y);
    bottom = Math.max(bottom, row.y + layout.rung.row);
  }
  return top > bottom ? undefined : { top, bottom };
}

/**
 * A CSS-pixel rectangle as `[x, y, w, h]` in whole device pixels: edges are rounded, not the
 * size, so neighbours keep their spacing at fractional ratios; a mark never vanishes.
 */
export function deviceRect(
  x: number,
  y: number,
  w: number,
  h: number,
  dpr: number,
): [number, number, number, number] {
  const x0 = Math.round(x * dpr);
  const y0 = Math.round(y * dpr);
  return [
    x0,
    y0,
    Math.max(1, Math.round((x + w) * dpr) - x0),
    Math.max(1, Math.round((y + h) * dpr) - y0),
  ];
}
