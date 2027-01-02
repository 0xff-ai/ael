// The boundary chart's geometry: the component as the hub, what depends on it to the left, what it
// contains, uses, forbids, owns and serves to the right. Each side stacks its relations under the
// type of what they reach (Components, Interfaces, States…). Within a type, each relation is a
// branch: a trunk from the hub carrying the relation's name, then a bus that ticks off to each
// target. Every row has a fixed height, so the connectors are drawn from this layout alone, with
// nothing measured. A side is laid out as if to the right of the hub; the chart mirrors the left.
import type { EntityKey, EntityKind } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { incomingLabel, outgoingLabel } from '../ael/labels';
import type { ComponentSpec, Edge, ExternSpec } from '../ael/schema';
import { forbidTarget, usedTarget } from '../ael/schema';
import type { FieldOf } from './fields';
import { referencedBy } from './references';

/** What the chart draws: every component field, so the field table is left empty. */
export const BOUNDARY_CHART_FIELDS = [
  'parent',
  'uses',
  'forbids',
  'implements',
  'satisfies',
  'preserves',
] as const satisfies readonly FieldOf<'component'>[];

/** What the chart draws for an extern: every extern field, so the field table is left empty. */
export const EXTERN_BOUNDARY_FIELDS = [
  'implements',
] as const satisfies readonly FieldOf<'extern'>[];

/** Row heights and gaps; the hub's height; the gutter the branches cross. */
export const CHART = {
  row: 28,
  heading: 20,
  /** The reason under the targets forbidden for it, and the room before the next ones. */
  note: 22,
  noteGap: 6,
  /** Between two branches of one type. */
  branchGap: 8,
  /** Between two types. */
  typeGap: 16,
  center: 48,
  hubLowest: 220,
  /** Rows a branch shows before it folds the rest into one "+N more" row. */
  shown: 6,
} as const;

/**
 * The gutter between hub and rows: the trunk curves to its branch's line by `curve`, runs level
 * under its label (centred on `label`) to the bus at `bus`, which ticks off to the rows at `width`.
 */
export const GUTTER = { width: 144, curve: 24, label: 74, bus: 124 } as const;

/** What the edge itself says: a use's purpose; a ban's reasons. */
export interface EdgeNotes {
  purpose?: string;
  reason?: string;
  per?: EntityKey;
}

export interface BoundaryEdge {
  target: EntityKey;
  /** `<kind>.<id>` of the target. */
  key: string;
  notes?: EdgeNotes;
}

/** `in`: what depends on the component or bans it. `out`: what it holds, reaches and serves. */
type Side = 'in' | 'out';

/** One relation to entities of one kind: a branch of the chart. */
export interface BoundaryGroup {
  /** Unique in a chart. */
  id: string;
  side: Side;
  /** The kind of every target. */
  kind: EntityKind;
  /** Read from the component: "uses", "used by". */
  label: string;
  forbid: boolean;
  /** Each target once. Targets forbidden for one reason stand together. */
  edges: BoundaryEdge[];
}

const present = (notes: EdgeNotes): EdgeNotes | undefined => {
  const kept = Object.fromEntries(Object.entries(notes).filter(([, v]) => v !== undefined));
  return Object.keys(kept).length === 0 ? undefined : kept;
};

const edgeTo = (target: EntityKey, notes: EdgeNotes = {}): BoundaryEdge => ({
  target,
  key: keyOf(target),
  notes: present(notes),
});

/** The id of why a target is forbidden: edges with the same one share a note row. */
const reasonOf = ({ notes }: BoundaryEdge): string =>
  [notes?.reason ?? '', notes?.per === undefined ? '' : keyOf(notes.per)].join('|');

/** Incoming relations the chart draws on the right: parts and possessions of the component. */
const HELD: ReadonlySet<string> = new Set(['parent', 'owner']);

/**
 * A component's or extern's boundaries, one group per relation and target kind, empty ones left
 * out. The right side reads: its parts, what it reaches (the bans right after the uses), what it
 * owns, what it serves. The decisions that affect it are not boundaries, and an invariant that it
 * preserves is not listed again as one it is in scope of.
 */
export function boundaryGroups(
  spec: ComponentSpec | ExternSpec,
  incoming: readonly Edge[] = [],
): BoundaryGroup[] {
  const split = (
    side: Side,
    rel: string,
    label: string,
    edges: readonly BoundaryEdge[],
  ): BoundaryGroup[] => {
    const once = new Map(edges.map((edge) => [edge.key, edge])).values();
    return [...Map.groupBy(once, (edge) => edge.target.kind)].map(([kind, some]) => ({
      id: `${side}.${rel}.${kind}`,
      side,
      kind,
      label,
      forbid: rel === 'forbids',
      edges: rel === 'forbids' ? [...Map.groupBy(some, reasonOf).values()].flat() : some,
    }));
  };
  const comp: ComponentSpec = spec;
  const out = (rel: 'implements' | 'satisfies' | 'preserves') =>
    split(
      'out',
      rel,
      outgoingLabel(rel),
      (comp[rel] ?? []).map((key) => edgeTo(key)),
    );
  const arriving = referencedBy([...incoming]);
  const held = (rel: string) =>
    arriving
      .filter((group) => group.rel === rel)
      .flatMap(({ refs }) =>
        split(
          'out',
          rel,
          incomingLabel(rel),
          refs.map((key) => edgeTo(key)),
        ),
      );
  const uses = split(
    'out',
    'uses',
    outgoingLabel('uses'),
    (comp.uses ?? []).map((use) => edgeTo(usedTarget(use), { purpose: use.purpose })),
  );
  const forbids = split(
    'out',
    'forbids',
    outgoingLabel('forbids'),
    (comp.forbids ?? []).map((forbid) =>
      edgeTo(forbidTarget(forbid), { reason: forbid.reason, per: forbid.per }),
    ),
  );
  const preserved = new Set((comp.preserves ?? []).map(keyOf));
  const dependents = arriving
    .filter(({ rel }) => !HELD.has(rel))
    .flatMap(({ rel, phrase, refs }) => {
      const listed = rel === 'scope' ? refs.filter((key) => !preserved.has(keyOf(key))) : refs;
      return split(
        'in',
        rel,
        phrase,
        listed.map((key) => edgeTo(key)),
      );
    });
  return [
    ...held('parent'),
    ...uses.filter(({ kind }) => kind === 'component'),
    ...forbids.filter(({ kind }) => kind === 'component'),
    ...uses.filter(({ kind }) => kind === 'extern'),
    ...forbids.filter(({ kind }) => kind === 'extern'),
    ...uses.filter(({ kind }) => kind !== 'component' && kind !== 'extern'),
    ...forbids.filter(({ kind }) => kind !== 'component' && kind !== 'extern'),
    ...out('implements'),
    ...held('owner'),
    ...out('satisfies'),
    ...out('preserves'),
    ...dependents.filter(({ kind }) => kind === 'component'),
    ...dependents.filter(({ kind }) => kind === 'extern'),
    ...dependents.filter(({ kind }) => kind !== 'component' && kind !== 'extern'),
  ];
}

/** One row: a target, why the ones over it are forbidden, or the fold standing for `more` targets.
 *  `y` is its centre. */
export type Slot =
  | { type: 'target'; group: string; key: string; y: number }
  | { type: 'note'; group: string; key: string; notes: EdgeNotes; y: number }
  | { type: 'more'; group: string; more: number; y: number };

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
  headings: Heading[];
  branches: Branch[];
  slots: Slot[];
}

/** The items a branch shows: all of them when open or few, else the first ones and a fold. */
export function visible<Item>(
  items: readonly Item[],
  open: boolean,
): { items: readonly Item[]; more: number } {
  if (open || items.length <= CHART.shown) {
    return { items, more: 0 };
  }
  const kept = CHART.shown - 1;
  return { items: items.slice(0, kept), more: items.length - kept };
}

/** The types in order of their first group, each with its groups. */
export const typesOf = (
  groups: readonly BoundaryGroup[],
): { kind: EntityKind; groups: BoundaryGroup[] }[] =>
  [...Map.groupBy(groups, (group) => group.kind)].map(([kind, some]) => ({ kind, groups: some }));

/** A forbidding branch's edges in runs of one reason. */
export const reasonRuns = (
  edges: readonly BoundaryEdge[],
): { key: string; notes?: EdgeNotes; edges: BoundaryEdge[] }[] =>
  [...Map.groupBy(edges, reasonOf)].map(([key, some]) => ({
    key,
    notes: some[0]?.notes,
    edges: some,
  }));

/** Rows of `groups` stacked under their type headings, from the top. */
export function boundaryLayout(
  groups: readonly BoundaryGroup[],
  open: ReadonlySet<string> = new Set(),
): ChartLayout {
  const headings: Heading[] = [];
  const branches: Branch[] = [];
  const slots: Slot[] = [];
  let y = 0;
  /** The centre of a row `tall` pixels high placed at `y`, which moves past it. */
  const place = (tall: number): number => {
    y += tall;
    return y - tall / 2;
  };
  for (const [typeIndex, type] of typesOf(groups).entries()) {
    if (typeIndex > 0) {
      y += CHART.typeGap;
    }
    headings.push({ kind: type.kind, y });
    y += CHART.heading;
    for (const [groupIndex, group] of type.groups.entries()) {
      if (groupIndex > 0) {
        y += CHART.branchGap;
      }
      const shown = visible(group.edges, open.has(group.id));
      const ticks: number[] = [];
      const runs = group.forbid
        ? reasonRuns(shown.items)
        : [{ key: '', notes: undefined, edges: shown.items }];
      for (const [runIndex, { key, notes, edges }] of runs.entries()) {
        if (runIndex > 0) {
          y += CHART.noteGap;
        }
        for (const edge of edges) {
          const at = place(CHART.row);
          slots.push({ type: 'target', group: group.id, key: edge.key, y: at });
          ticks.push(at);
        }
        if (notes !== undefined) {
          slots.push({ type: 'note', group: group.id, key, notes, y: place(CHART.note) });
        }
      }
      if (shown.more > 0) {
        const at = place(CHART.row);
        slots.push({ type: 'more', group: group.id, more: shown.more, y: at });
        ticks.push(at);
      }
      const top = ticks[0] ?? y;
      const bottom = ticks.at(-1) ?? y;
      branches.push({ group, y: (top + bottom) / 2, top, bottom });
    }
  }
  return { height: Math.max(y, CHART.center), headings, branches, slots };
}

/**
 * Centre line of the hub, where every trunk starts: the middle of the shorter side as it opens, and
 * no lower than `hubLowest`. It does not depend on what is unfolded, so unfolding a branch moves
 * only what is below it.
 */
export function hubCenter(sides: readonly (readonly BoundaryGroup[])[]): number {
  const heights = sides
    .filter((groups) => groups.length > 0)
    .map((groups) => boundaryLayout(groups).height);
  return Math.min(CHART.hubLowest, Math.min(...heights, 2 * CHART.hubLowest) / 2);
}

/** Where a tick stops short of its row, leaving room for the end mark. */
export const MARK_ROOM = { arrow: 7, forbid: 10, none: 2 } as const;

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
