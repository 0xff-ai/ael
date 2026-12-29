import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf } from '../ael/schema';
import { GRAPH_WORKSPACES } from '../diagrams/testing';
import { fixtureGraph } from '../testing/live';
import type { BoundaryEdges, BoundaryGroup, ChartLayout } from './BoundaryChart.layout';
import {
  boundaryEdges,
  boundaryLayout,
  CHART,
  edgeCount,
  GROUP_KIND,
  GROUPS,
  typesOf,
} from './BoundaryChart.layout';

const ALL_OPEN: ReadonlySet<BoundaryGroup> = new Set(GROUPS);

/** How many targets each group holds: all the layout's geometry depends on. */
const shape = (edges: BoundaryEdges) => GROUPS.map((g) => edges[g].length).join('/');

/** The boundaries of the fixtures' components, one component per shape. */
const boundaries = [
  ...Map.groupBy(
    GRAPH_WORKSPACES.flatMap((ws) =>
      fixtureGraph(ws)
        .byKind('component')
        .map(({ entity }) => {
          const body = bodyOf(entity.body);
          if (body.kind !== 'component') {
            throw new Error(keyOf(entity.key));
          }
          return { name: `${ws} ${keyOf(entity.key)}`, edges: boundaryEdges(body.spec) };
        }),
    ),
    (c) => shape(c.edges),
  ).values(),
].flatMap((same) => same.slice(0, 1));

/** Every row box (heading or slot), top to bottom. */
const rows = (layout: ChartLayout) =>
  [
    ...layout.headings.map((h) => ({ top: h.y, bottom: h.y + CHART.heading })),
    ...layout.slots.map((s) => ({ top: s.y - CHART.row / 2, bottom: s.y + CHART.row / 2 })),
  ].sort((a, b) => a.top - b.top);

describe('boundaryEdges', () => {
  it('keeps the reason and requirement on the forbidden target', () => {
    const target = { kind: 'component', id: 'legacy' } as const;
    const per = { kind: 'requirement', id: 'isolation' } as const;
    const reason = 'Keep the engine independent';
    const edges = boundaryEdges({
      external: false,
      forbids: [{ ...target, reason, per }],
    });
    expect(edges.forbids).toMatchObject([{ target, notes: { reason, per } }]);
  });

  it('keeps a bare reference without notes', () => {
    const edges = boundaryEdges({
      external: false,
      uses: [{ kind: 'component', id: 'gix' }],
      forbids: [{ kind: 'component', id: 'ael_ast' }],
    });
    expect(edges.uses).toEqual([
      { group: 'uses', target: { kind: 'component', id: 'gix' }, key: 'component.gix' },
    ]);
    expect(edges.forbids[0]?.notes).toBeUndefined();
  });

  it('splits uses by the kind of the target, each with its purpose', () => {
    const component = { kind: 'component', id: 'store' } as const;
    const target = { kind: 'interface', id: 'store' } as const;
    const purpose = 'Submits jobs.';
    const edges = boundaryEdges({ external: false, uses: [{ ...target, purpose }, component] });
    expect(edges.uses).toEqual([{ group: 'uses', target: component, key: 'component.store' }]);
    expect(edges.uses_interface).toEqual([
      { group: 'uses_interface', target, key: 'interface.store', notes: { purpose } },
    ]);
    expect(typesOf(edges)).toEqual([
      { kind: 'component', groups: ['uses'] },
      { kind: 'interface', groups: ['uses_interface'] },
    ]);
  });

  it('lists a target once per group', () => {
    const gix = { kind: 'component', id: 'gix' } as const;
    const edges = boundaryEdges({
      external: false,
      uses: [gix, { ...gix, purpose: 'again' }],
    });
    expect(edges.uses).toHaveLength(1);
  });
});

describe('boundaryLayout', () => {
  it('has fixtures that fold and fixtures that do not', () => {
    const largest = boundaries.map((b) => Math.max(...GROUPS.map((g) => b.edges[g].length)));
    expect(largest.some((n) => n > CHART.shown)).toBe(true);
    expect(largest.some((n) => n > 0 && n <= CHART.shown)).toBe(true);
  });

  for (const { name, edges } of boundaries) {
    // Opening the groups changes nothing unless one of them folds.
    const folds = GROUPS.some((g) => edges[g].length > CHART.shown);
    for (const open of folds ? [new Set<BoundaryGroup>(), ALL_OPEN] : [new Set<BoundaryGroup>()]) {
      describe(`${name}${open.size > 0 ? ' (open)' : ''}`, () => {
        const layout = boundaryLayout(edges, open);

        it('stacks the rows without overlaps, inside the chart, the hub centred', () => {
          const boxes = rows(layout);
          for (const [i, box] of boxes.entries()) {
            expect(box.top).toBeGreaterThanOrEqual(0);
            expect(box.bottom).toBeLessThanOrEqual(layout.height);
            const next = boxes[i + 1];
            if (next !== undefined) {
              expect(next.top).toBeGreaterThanOrEqual(box.bottom);
            }
          }
          expect(layout.center).toBe(layout.height / 2);
          expect(layout.height).toBeGreaterThanOrEqual(CHART.center);
        });

        it('heads each type once, its branches under it, each branch on its own rows', () => {
          const kinds = layout.headings.map((h) => h.kind);
          expect(new Set(kinds).size).toBe(kinds.length);
          expect(kinds).toEqual(typesOf(edges).map((t) => t.kind));
          for (const branch of layout.branches) {
            const own = layout.slots.filter((s) => s.group === branch.group);
            expect(branch.top).toBe(own[0]?.y);
            expect(branch.bottom).toBe(own.at(-1)?.y);
            expect(branch.y).toBe((branch.top + branch.bottom) / 2);
            const heading = layout.headings.find((h) => h.kind === GROUP_KIND[branch.group]);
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
          for (const group of GROUPS) {
            const targets = layout.slots.filter((s) => s.group === group && s.type === 'target');
            const more = layout.slots.find((s) => s.group === group && s.type === 'more');
            const total = edges[group].length;
            expect(new Set(targets.map((s) => (s.type === 'target' ? s.key : ''))).size).toBe(
              targets.length,
            );
            if (open.has(group) || total <= CHART.shown) {
              expect(targets).toHaveLength(total);
              expect(more).toBeUndefined();
            } else {
              expect(targets).toHaveLength(CHART.shown - 1);
              expect(more?.type === 'more' && more.more).toBe(total - (CHART.shown - 1));
            }
            expect(layout.branches.some((b) => b.group === group)).toBe(total > 0);
          }
        });
      });
    }
  }

  it('draws nothing but the hub for a component without boundaries', () => {
    const empty: BoundaryEdges = {
      satisfies: [],
      preserves: [],
      uses: [],
      uses_interface: [],
      implements: [],
      forbids: [],
    };
    expect(edgeCount(empty)).toBe(0);
    expect(boundaryLayout(empty)).toEqual({
      height: CHART.center,
      center: CHART.center / 2,
      headings: [],
      branches: [],
      slots: [],
    });
  });
});
