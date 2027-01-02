// Sidemap geometry in CSS pixels, independent of the canvas that draws it: one row per entity in
// the Explorer's order, each section a gap apart and what a component holds stepped in under it, so
// the map is the document's own outline. Rows
// step down a ladder of sizes until the whole document fits the column, so it never scrolls on
// a real spec and stays a map on a huge one. A row leads with its facet colour; its bar reads as
// a line of the document, its length the entity's edges against the graph's busiest entity (from
// a floor, so a leaf is still a line), so hubs read at a glance whatever the graph's scale. Hit
// testing reads the same layout the drawing uses.
import type { EntityKind } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import type { Section } from '../reading/order';

export const SIDEMAP = {
  /** Space above the first row and below the last. */
  top: 12,
  /** Left edge of the lane, and the space kept clear on its right. */
  inset: 9,
  right: 7,
  /** The facet-coloured lead mark, then a gap before the bar. */
  lead: 3,
  leadGap: 2,
  /** How far a row steps in for each component that holds it. */
  step: 4,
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

/** An entity, and how many components hold it. */
export interface SidemapEntry {
  detail: ShowEntityDetail;
  depth: number;
}

/** A section's entities: what a component's sections hold steps in once more than it. */
function entriesOf({ lead, items, sections }: Section, depth = 0): SidemapEntry[] {
  const within = lead === undefined ? depth : depth + 1;
  return [
    ...(lead === undefined ? [] : [{ detail: lead, depth }]),
    ...items.map((detail) => ({ detail, depth: within })),
    ...sections.flatMap((section) => entriesOf(section, within)),
  ];
}

/**
 * The runs of entities that stand a gap apart: each section's own, and each top-level component with
 * all it holds. Components that hold nothing share a run.
 */
export function sidemapGroups(sections: readonly Section[]): SidemapEntry[][] {
  const groups: SidemapEntry[][] = [];
  let bare: SidemapEntry[] | undefined;
  for (const section of sections) {
    if (section.lead === undefined) {
      bare = undefined;
      const own = section.items.map((detail) => ({ detail, depth: 0 }));
      groups.push(...[own, ...sidemapGroups(section.sections)].filter((run) => run.length > 0));
      continue;
    }
    const entries = entriesOf(section);
    if (entries.length > 1) {
      bare = undefined;
      groups.push(entries);
    } else if (bare === undefined) {
      bare = entries;
      groups.push(bare);
    } else {
      bare.push(...entries);
    }
  }
  return groups;
}

interface SidemapRow {
  key: string;
  kind: EntityKind;
  /** Top of the row. */
  y: number;
  /** How far it steps in, in whole pixels. */
  indent: number;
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
  groups: readonly (readonly SidemapEntry[])[],
  rung: Rung,
  width: number,
): SidemapLayout {
  const entries = groups.flat();
  // Every bar keeps one scale, so the deepest row's sets it.
  const room = barRoom(width) - SIDEMAP.step * Math.max(0, ...entries.map(({ depth }) => depth));
  const busiest = Math.max(1, ...entries.map(({ detail }) => edgesOf(detail)));
  const rows: SidemapRow[] = [];
  let y = SIDEMAP.top;
  for (const group of groups) {
    if (group.length === 0) {
      continue;
    }
    if (rows.length > 0) {
      y += rung.groupGap - rung.gap;
    }
    for (const { detail, depth } of group) {
      const share = SIDEMAP.floor + (1 - SIDEMAP.floor) * (edgesOf(detail) / busiest);
      rows.push({
        key: keyOf(detail.entity.key),
        kind: detail.entity.key.kind,
        y,
        indent: depth * SIDEMAP.step,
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
  groups: readonly (readonly SidemapEntry[])[],
  { width, height }: { width: number; height: number },
): SidemapLayout {
  let fit = place(groups, LADDER.at(-1) ?? LADDER[0], width);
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
