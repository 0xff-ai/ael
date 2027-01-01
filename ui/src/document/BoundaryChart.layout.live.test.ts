import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf } from '../ael/schema';
import { GRAPH_WORKSPACES } from '../diagrams/testing';
import { fixtureGraph } from '../testing/live';
import type { BoundaryGroup, ChartLayout } from './BoundaryChart.layout';
import { boundaryGroups, boundaryLayout, CHART, hubCenter, typesOf } from './BoundaryChart.layout';

/** What a layout's geometry depends on: how many targets each group holds, and for how many reasons. */
const shape = (groups: readonly BoundaryGroup[]) =>
  groups
    .map(
      ({ id, edges }) =>
        `${id}:${edges.length}:${new Set(edges.map(({ notes }) => JSON.stringify(notes))).size}`,
    )
    .join('/');

/** Each side of the fixtures' components, one per shape. */
const boundaries = [
  ...Map.groupBy(
    GRAPH_WORKSPACES.flatMap((ws) =>
      fixtureGraph(ws)
        .byKind('component')
        .flatMap(({ entity, incoming }) => {
          const body = bodyOf(entity.body);
          expect.assert(body.kind === 'component', `${keyOf(entity.key)} is a component`);
          const groups = boundaryGroups(body.spec, incoming);
          return (['in', 'out'] as const).map((side) => ({
            name: `${ws} ${keyOf(entity.key)} ${side}`,
            groups: groups.filter((group) => group.side === side),
          }));
        }),
    ),
    (c) => shape(c.groups),
  ).values(),
].flatMap((same) => same.slice(0, 1));

/** Every row box (heading or slot), top to bottom. */
const rows = (layout: ChartLayout) =>
  [
    ...layout.headings.map((h) => ({ top: h.y, bottom: h.y + CHART.heading })),
    ...layout.slots.map((s) => {
      const half = (s.type === 'note' ? CHART.note : CHART.row) / 2;
      return { top: s.y - half, bottom: s.y + half };
    }),
  ].sort((a, b) => a.top - b.top);

const component = (id: string) => ({ kind: 'component', id }) as const;
const only = (groups: readonly BoundaryGroup[], id: string): BoundaryGroup => {
  const group = groups.find((g) => g.id === id);
  expect.assert(group !== undefined, `the group ${id}`);
  return group;
};

describe('boundaryGroups', () => {
  it('keeps the reason and requirement on the forbidden target', () => {
    const per = { kind: 'requirement', id: 'isolation' } as const;
    const reason = 'Keep the engine independent';
    const groups = boundaryGroups({
      external: false,
      forbids: [{ ...component('legacy'), reason, per }, component('ael_ast')],
    });
    expect(only(groups, 'out.forbids.component').edges).toEqual([
      { target: component('legacy'), key: 'component.legacy', notes: { reason, per } },
      { target: component('ael_ast'), key: 'component.ael_ast', notes: undefined },
    ]);
  });

  it('puts targets forbidden for one reason together, each run over its reason', () => {
    const [a, b] = ['First.', 'Second.'];
    const groups = boundaryGroups({
      external: false,
      forbids: [
        { ...component('x'), reason: a },
        { ...component('y'), reason: b },
        { ...component('z'), reason: a },
      ],
    });
    const { slots, branches } = boundaryLayout(groups);
    expect(slots.map((s) => (s.type === 'target' ? s.key : s.type))).toEqual([
      'component.x',
      'component.z',
      'note',
      'component.y',
      'note',
    ]);
    expect(branches[0]?.bottom).toBe(slots[3]?.y);
  });

  it('splits uses by the kind of the target, each with its purpose', () => {
    const target = { kind: 'interface', id: 'store' } as const;
    const purpose = 'Submits jobs.';
    const groups = boundaryGroups({
      external: false,
      uses: [{ ...target, purpose }, component('store')],
    });
    expect(groups.map(({ id }) => id)).toEqual(['out.uses.component', 'out.uses.interface']);
    expect(only(groups, 'out.uses.interface').edges).toEqual([
      { target, key: 'interface.store', notes: { purpose } },
    ]);
  });

  it('lists a target once per group', () => {
    const groups = boundaryGroups({
      external: false,
      uses: [component('gix'), { ...component('gix'), purpose: 'again' }],
    });
    expect(only(groups, 'out.uses.component').edges).toHaveLength(1);
  });

  it('puts dependents on the left, parts and possessions on the right', () => {
    const hub = component('hub');
    const invariant = (id: string) => ({ kind: 'invariant', id }) as const;
    const groups = boundaryGroups({ external: false, preserves: [invariant('kept')] }, [
      { src: component('user'), rel: 'uses', dst: hub },
      { src: component('part'), rel: 'parent', dst: hub },
      { src: { kind: 'operation', id: 'run' }, rel: 'owner', dst: hub },
      { src: { kind: 'decision', id: 'why' }, rel: 'affects', dst: hub },
      { src: invariant('kept'), rel: 'scope', dst: hub },
      { src: invariant('wider'), rel: 'scope', dst: hub },
    ]);
    const targets = (side: 'in' | 'out') =>
      groups.filter((g) => g.side === side).flatMap((g) => g.edges.map((e) => e.key));
    expect(targets('in')).toEqual(['component.user', 'invariant.wider']);
    expect(targets('out')).toEqual(['component.part', 'operation.run', 'invariant.kept']);
  });
});

describe('boundaryLayout', () => {
  it('has fixtures that fold and fixtures that do not', () => {
    const largest = boundaries.flatMap((b) => b.groups.map((g) => g.edges.length));
    expect(largest.some((n) => n > CHART.shown)).toBe(true);
    expect(largest.some((n) => n > 0 && n <= CHART.shown)).toBe(true);
  });

  for (const { name, groups } of boundaries) {
    // Opening the groups changes nothing unless one of them folds.
    const folds = groups.some((g) => g.edges.length > CHART.shown);
    const all = new Set(groups.map(({ id }) => id));
    for (const open of folds ? [new Set<string>(), all] : [new Set<string>()]) {
      describe(`${name}${open.size > 0 ? ' (open)' : ''}`, () => {
        const layout = boundaryLayout(groups, open);

        it('stacks the rows without overlaps, inside the chart', () => {
          const boxes = rows(layout);
          for (const [i, box] of boxes.entries()) {
            expect(box.top).toBeGreaterThanOrEqual(0);
            expect(box.bottom).toBeLessThanOrEqual(layout.height);
            const next = boxes[i + 1];
            if (next !== undefined) {
              expect(next.top).toBeGreaterThanOrEqual(box.bottom);
            }
          }
          expect(layout.height).toBeGreaterThanOrEqual(CHART.center);
        });

        it('heads each type once, its branches under it, each branch on its own rows', () => {
          const kinds = layout.headings.map((h) => h.kind);
          expect(new Set(kinds).size).toBe(kinds.length);
          expect(kinds).toEqual(typesOf(groups).map((t) => t.kind));
          for (const branch of layout.branches) {
            const own = layout.slots.filter(
              (s) => s.group === branch.group.id && s.type !== 'note',
            );
            expect(branch.top).toBe(own[0]?.y);
            expect(branch.bottom).toBe(own.at(-1)?.y);
            expect(branch.y).toBe((branch.top + branch.bottom) / 2);
            const heading = layout.headings.find((h) => h.kind === branch.group.kind);
            expect(heading?.y ?? Number.POSITIVE_INFINITY).toBeLessThan(branch.top);
          }
        });

        it('keeps the relation labels apart, every target shown once or folded', () => {
          const ys = layout.branches.map((b) => b.y);
          for (const [i, y] of ys.entries()) {
            const next = ys[i + 1];
            if (next !== undefined) {
              expect(next - y).toBeGreaterThanOrEqual(CHART.row);
            }
          }
          for (const { id, edges } of groups) {
            const targets = layout.slots.filter((s) => s.group === id && s.type === 'target');
            const more = layout.slots.find((s) => s.group === id && s.type === 'more');
            const total = edges.length;
            expect(new Set(targets.map((s) => (s.type === 'target' ? s.key : ''))).size).toBe(
              targets.length,
            );
            if (open.has(id) || total <= CHART.shown) {
              expect(targets).toHaveLength(total);
              expect(more).toBeUndefined();
            } else {
              expect(targets).toHaveLength(CHART.shown - 1);
              expect(more?.type === 'more' && more.more).toBe(total - (CHART.shown - 1));
            }
            expect(layout.branches.map((b) => b.group.id)).toContain(id);
          }
        });
      });
    }
  }

  it('draws nothing but the hub for a component without boundaries', () => {
    expect(boundaryGroups({ external: false })).toEqual([]);
    expect(boundaryLayout([])).toEqual({
      height: CHART.center,
      headings: [],
      branches: [],
      slots: [],
    });
  });

  it('keeps the hub beside the rows of every side', () => {
    for (const { groups } of boundaries.filter((side) => side.groups.length > 0)) {
      const center = hubCenter([groups]);
      expect(center).toBeGreaterThanOrEqual(CHART.center / 2);
      expect(center).toBeLessThanOrEqual(boundaryLayout(groups).height / 2);
    }
  });
});
