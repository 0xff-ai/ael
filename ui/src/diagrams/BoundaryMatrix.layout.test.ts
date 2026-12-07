import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf, type ComponentSpec, forbidTarget, useTarget } from '../ael/schema';
import { fixtureGraph } from '../testing/live';
import { layoutBoundaryMatrix } from './BoundaryMatrix.layout';
import {
  GRAPH_WORKSPACES,
  labelOverlaps,
  MEASURERS,
  outOfBounds,
  strokeCrossings,
} from './testing';

// The oracle reads component bodies; the layout reads the engine's edges.
const components = (ws: string) =>
  fixtureGraph(ws)
    .byKind('component')
    .flatMap((d) => {
      const body = bodyOf(d.entity.body);
      return body.kind === 'component' ? [[keyOf(d.entity.key), body.spec] as const] : [];
    });

const expectedMarks = (specs: ReadonlyMap<string, ComponentSpec>) =>
  [...specs].flatMap(([src, spec]) => [
    ...(spec.uses ?? []).map((d) => `${src} uses ${keyOf(useTarget(d))}`),
    ...(spec.forbids ?? []).map((d) => `${src} forbids ${keyOf(forbidTarget(d))}`),
    ...(spec.parent === undefined ? [] : [`${keyOf(spec.parent)} contains ${src}`]),
  ]);

describe('layoutBoundaryMatrix', () => {
  it('runs over every fixture graph, scenarios included', () => {
    expect(GRAPH_WORKSPACES).toEqual(
      expect.arrayContaining(['self', 'redis', 'stripe', 'scenarios/forbidden-dep']),
    );
  });

  it('numbers redis as the approved board does', () => {
    const g = layoutBoundaryMatrix(fixtureGraph('redis'), MEASURERS[1]?.measure ?? (() => 0));
    expect(g.rows.map((r) => r.key.id)).toEqual([
      'event_loop',
      'networking',
      'command_table',
      'keyspace',
      'expire',
      'multi',
      'persistence',
      'rdb',
      'aof',
      'replication',
      'os_kernel',
    ]);
  });

  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      for (const ws of GRAPH_WORKSPACES) {
        describe(ws, () => {
          const g = layoutBoundaryMatrix(fixtureGraph(ws), measure);
          const specs = new Map(components(ws));
          const order = g.rows.map((r) => keyOf(r.key));

          it('has one row and one column per component', () => {
            expect([...order].sort()).toEqual([...specs.keys()].sort());
          });

          it('marks every uses/forbids/contains relation exactly once, and nothing else', () => {
            const drawn = g.marks.map((m) => `${order[m.row]} ${m.kind} ${order[m.col]}`);
            expect(drawn.sort()).toEqual(expectedMarks(specs).sort());
          });

          it('puts parents before children and externals last', () => {
            for (const [key, spec] of specs) {
              if (spec.parent !== undefined && !spec.external) {
                expect(order.indexOf(keyOf(spec.parent))).toBeLessThan(order.indexOf(key));
              }
            }
            const external = order.map((k) => specs.get(k)?.external === true);
            expect(external).toEqual([...external].sort((a, b) => Number(a) - Number(b)));
          });

          it('no two label boxes overlap and no stroke crosses one', () => {
            expect(labelOverlaps(g)).toEqual([]);
            expect(strokeCrossings(g)).toEqual([]);
            expect(outOfBounds(g)).toEqual([]);
          });
        });
      }
    });
  }
});
