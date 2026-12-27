import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf, type ComponentSpec } from '../ael/schema';
import { GRAPH_WORKSPACES } from '../diagrams/testing';
import { fixtureGraph } from '../testing/live';
import {
  type BoundaryEdges,
  type BoundaryGroup,
  boundaryEdges,
  boundaryLayout,
  CHART,
  type ChartLayout,
  edgeCount,
  GROUP_KIND,
  GROUPS,
  typesOf,
} from './BoundaryChart.layout';

const specOf = (ws: string, key: string): ComponentSpec => {
  const d = fixtureGraph(ws).get(key);
  if (d === undefined) throw new Error(`${ws} has no ${key}`);
  const body = bodyOf(d.entity.body);
  if (body.kind !== 'component') throw new Error(`${key} is not a component`);
  return body.spec;
};

const components = GRAPH_WORKSPACES.flatMap((ws) =>
  fixtureGraph(ws)
    .byKind('component')
    .map((d) => ({ name: `${ws} ${keyOf(d.entity.key)}`, spec: specOf(ws, keyOf(d.entity.key)) })),
);

const ALL_OPEN: ReadonlySet<BoundaryGroup> = new Set(GROUPS);

/** Every row box (heading or slot), top to bottom. */
const rows = (layout: ChartLayout) =>
  [
    ...layout.headings.map((h) => ({ top: h.y, bottom: h.y + CHART.heading })),
    ...layout.slots.map((s) => ({ top: s.y - CHART.row / 2, bottom: s.y + CHART.row / 2 })),
  ].sort((a, b) => a.top - b.top);

describe('boundaryEdges', () => {
  it('reads every boundary of AEL model, its bans with their reasons', () => {
    const edges = boundaryEdges(specOf('self', 'component.ael_model'));
    expect(edges.forbids).toHaveLength(7);
    expect(edges.forbids.map((e) => e.key)).toContain('component.ael_langs');
    expect(edges.forbids.every((e) => e.group === 'forbids')).toBe(true);
    expect(edges.forbids.some((e) => (e.notes?.per ?? []).length > 0)).toBe(true);
    expect(edges.satisfies.map((e) => e.key)).toContain('requirement.deterministic_verification');
  });

  it('keeps a bare reference without notes', () => {
    const edges = boundaryEdges({
      external: false,
      visibility: 'public',
      uses: [{ kind: 'component', id: 'gix' }],
      forbids: [{ target: { kind: 'component', id: 'ael_ast' }, per: [] }],
    });
    expect(edges.uses).toEqual([
      { group: 'uses', target: { kind: 'component', id: 'gix' }, key: 'component.gix' },
    ]);
    expect(edges.forbids[0]?.notes).toBeUndefined();
  });

  it('lists a target once per group', () => {
    const gix = { kind: 'component', id: 'gix' } as const;
    const edges = boundaryEdges({
      external: false,
      visibility: 'public',
      uses: [gix, { target: gix, purpose: 'again' }],
    });
    expect(edges.uses).toHaveLength(1);
  });
});

describe('boundaryLayout', () => {
  for (const c of components) {
    for (const open of [new Set<BoundaryGroup>(), ALL_OPEN]) {
      describe(`${c.name}${open.size > 0 ? ' (open)' : ''}`, () => {
        const edges = boundaryEdges(c.spec);
        const layout = boundaryLayout(edges, open);

        it('stacks the rows without overlaps, inside the chart, the hub centred', () => {
          const boxes = rows(layout);
          for (const [i, box] of boxes.entries()) {
            expect(box.top).toBeGreaterThanOrEqual(0);
            expect(box.bottom).toBeLessThanOrEqual(layout.height);
            const next = boxes[i + 1];
            if (next !== undefined) expect(next.top).toBeGreaterThanOrEqual(box.bottom);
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
            if (next !== undefined) expect(next - y).toBeGreaterThanOrEqual(CHART.row);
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

  it('folds Workbench’s seven bans to five and "+2 more", under Components', () => {
    const layout = boundaryLayout(boundaryEdges(specOf('self', 'component.workbench')));
    const forbids = layout.slots.filter((s) => s.group === 'forbids');
    expect(forbids.map((s) => s.type)).toEqual([
      'target',
      'target',
      'target',
      'target',
      'target',
      'more',
    ]);
    expect(forbids.at(-1)).toMatchObject({ type: 'more', more: 2 });
    expect(layout.headings.map((h) => h.kind)).toEqual(['component', 'requirement', 'invariant']);
  });

  it('draws nothing but the hub for a component without boundaries', () => {
    const empty: BoundaryEdges = {
      satisfies: [],
      preserves: [],
      uses: [],
      consumes: [],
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
