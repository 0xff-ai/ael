// The boundary chart's geometry: the component as the hub, every boundary fanning out from it
// to the right, gathered under the type of what it reaches (Components, Interfaces,
// Requirements, Invariants). Within a type, each relation is a branch: a trunk from the hub
// carrying the relation's name, then a bus that ticks off to each target. Every row has a fixed
// height, so the connectors are drawn from this layout alone, with nothing measured.
import type { EntityKey, EntityKind } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ComponentSpec } from '../ael/schema';
import { forbidTarget, usedTarget } from '../ael/schema';
import type { FieldOf } from './fields';

/** What the chart draws: every component field, so the field table is left empty. */
export const BOUNDARY_CHART_FIELDS = [
  'parent',
  'external',
  'uses',
  'forbids',
  'implements',
  'satisfies',
  'preserves',
] as const satisfies readonly FieldOf<'component'>[];

/**
 * Branches top to bottom: what it reaches (the bans right after the uses), then what it serves.
 * `uses` reaches components and interfaces, so it takes one branch under each type.
 */
export const GROUPS = [
  'uses',
  'forbids',
  'uses_interface',
  'implements',
  'satisfies',
  'preserves',
] as const;
export type BoundaryGroup = (typeof GROUPS)[number];

/** The kind of every target on a branch. */
export const GROUP_KIND: Record<BoundaryGroup, EntityKind> = {
  uses: 'component',
  forbids: 'component',
  uses_interface: 'interface',
  implements: 'interface',
  satisfies: 'requirement',
  preserves: 'invariant',
};

/** The relation a branch shows, as its label reads. */
export const relationOf = (group: BoundaryGroup): string =>
  group === 'uses_interface' ? 'uses' : group;

/** Row heights and gaps; the hub's height; the gutter the branches cross. */
export const CHART = {
  row: 28,
  heading: 20,
  /** Between two branches of one type. */
  branchGap: 8,
  /** Between two types. */
  typeGap: 16,
  center: 40,
  /** Rows a branch shows before it folds the rest into one "+N more" row. */
  shown: 6,
} as const;

/**
 * The gutter between hub and rows: the trunk curves to its branch's line by `curve`, runs level
 * under its label (centred on `label`) to the bus at `bus`, which ticks off to the rows at `width`.
 */
export const GUTTER = { width: 120, curve: 24, label: 62, bus: 100 } as const;

/** What the edge itself says: a use's purpose; a ban's reasons. */
export interface EdgeNotes {
  purpose?: string;
  reason?: string;
  per?: EntityKey;
}

export interface BoundaryEdge {
  group: BoundaryGroup;
  target: EntityKey;
  /** `<kind>.<id>` of the target. */
  key: string;
  notes?: EdgeNotes;
}

export type BoundaryEdges = Record<BoundaryGroup, BoundaryEdge[]>;

const present = (notes: EdgeNotes): EdgeNotes | undefined => {
  const kept = Object.fromEntries(Object.entries(notes).filter(([, v]) => v !== undefined));
  return Object.keys(kept).length === 0 ? undefined : kept;
};

/** A component's boundaries by group, each target once, in spec order. */
export function boundaryEdges(spec: ComponentSpec): BoundaryEdges {
  const once = (edges: BoundaryEdge[]) => [...new Map(edges.map((e) => [e.key, e])).values()];
  const edge = (group: BoundaryGroup, target: EntityKey, notes?: EdgeNotes): BoundaryEdge => {
    const kept = notes === undefined ? undefined : present(notes);
    return { group, target, key: keyOf(target), ...(kept === undefined ? {} : { notes: kept }) };
  };
  const refs = (group: BoundaryGroup, keys: readonly EntityKey[] | undefined) =>
    once((keys ?? []).map((r) => edge(group, r)));
  const uses = (group: 'uses' | 'uses_interface') =>
    once(
      (spec.uses ?? [])
        .filter((u) => u.kind === GROUP_KIND[group])
        .map((u) => edge(group, usedTarget(u), { purpose: u.purpose })),
    );
  return {
    satisfies: refs('satisfies', spec.satisfies),
    preserves: refs('preserves', spec.preserves),
    implements: refs('implements', spec.implements),
    uses: uses('uses'),
    uses_interface: uses('uses_interface'),
    forbids: once(
      (spec.forbids ?? []).map((forbid) =>
        edge('forbids', forbidTarget(forbid), { reason: forbid.reason, per: forbid.per }),
      ),
    ),
  };
}

export const edgeCount = (edges: BoundaryEdges): number =>
  GROUPS.reduce((n, g) => n + edges[g].length, 0);

/** One row: a target, or the fold standing for `more` targets. `y` is its centre. */
export type Slot =
  | { type: 'target'; group: BoundaryGroup; key: string; y: number }
  | { type: 'more'; group: BoundaryGroup; more: number; y: number };

/** A type's heading row; `y` is its top. */
interface Heading {
  kind: EntityKind;
  y: number;
}

/** A relation's branch: its trunk and label on `y`, its bus from `top` to `bottom`. */
interface Branch {
  group: BoundaryGroup;
  y: number;
  top: number;
  bottom: number;
}

export interface ChartLayout {
  height: number;
  /** Centre line of the hub, where every trunk starts. */
  center: number;
  headings: Heading[];
  branches: Branch[];
  slots: Slot[];
}

/** The targets a branch shows: all of them when open or few, else the first ones and a fold. */
export function visible(
  keys: readonly string[],
  open: boolean,
): { keys: readonly string[]; more: number } {
  if (open || keys.length <= CHART.shown) {
    return { keys, more: 0 };
  }
  const kept = CHART.shown - 1;
  return { keys: keys.slice(0, kept), more: keys.length - kept };
}

/** The types in order, each with its non-empty branches. */
export function typesOf(edges: BoundaryEdges): { kind: EntityKind; groups: BoundaryGroup[] }[] {
  const out: { kind: EntityKind; groups: BoundaryGroup[] }[] = [];
  for (const group of GROUPS) {
    if (edges[group].length === 0) {
      continue;
    }
    const kind = GROUP_KIND[group];
    const last = out.at(-1);
    if (last?.kind === kind) {
      last.groups.push(group);
    } else {
      out.push({ kind, groups: [group] });
    }
  }
  return out;
}

/** Rows stacked under their type headings; the hub centred on the whole. */
export function boundaryLayout(
  edges: BoundaryEdges,
  open: ReadonlySet<BoundaryGroup> = new Set(),
): ChartLayout {
  const headings: Heading[] = [];
  const branches: Branch[] = [];
  const slots: Slot[] = [];
  let y = 0;
  for (const [typeIndex, type] of typesOf(edges).entries()) {
    if (typeIndex > 0) {
      y += CHART.typeGap;
    }
    headings.push({ kind: type.kind, y });
    y += CHART.heading;
    for (const [groupIndex, group] of type.groups.entries()) {
      if (groupIndex > 0) {
        y += CHART.branchGap;
      }
      const shown = visible(
        edges[group].map((e) => e.key),
        open.has(group),
      );
      const first = y + CHART.row / 2;
      for (const key of shown.keys) {
        slots.push({ type: 'target', group, key, y: y + CHART.row / 2 });
        y += CHART.row;
      }
      if (shown.more > 0) {
        slots.push({ type: 'more', group, more: shown.more, y: y + CHART.row / 2 });
        y += CHART.row;
      }
      const last = y - CHART.row / 2;
      branches.push({ group, y: (first + last) / 2, top: first, bottom: last });
    }
  }
  const height = Math.max(y, CHART.center);
  return { height, center: height / 2, headings, branches, slots };
}

/** Where a tick stops short of its row, leaving room for the end mark. */
export const MARK_ROOM = { arrow: 7, forbid: 10 } as const;

/** A trunk: from the hub's side at `center`, curving to the branch line `y`, level to the bus. */
export function trunk(center: number, y: number): string {
  const { curve, bus } = GUTTER;
  const mid = curve / 2;
  return `M 0 ${center} C ${mid} ${center}, ${mid} ${y}, ${curve} ${y} H ${bus}`;
}

/** A tick: down (or up) the bus from the branch line `from` to the row at `to`, then out to it. */
export function tick(from: number, to: number, room: number): string {
  const { bus, width } = GUTTER;
  const end = width - room;
  const radius = Math.min(4, Math.abs(to - from));
  if (radius === 0) {
    return `M ${bus} ${from} H ${end}`;
  }
  const turn = to > from ? to - radius : to + radius;
  return `M ${bus} ${from} V ${turn} Q ${bus} ${to}, ${bus + radius} ${to} H ${end}`;
}
