import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf, type StateSpec } from '../ael/schema';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { layoutStateRail, RAIL_WIDTH } from './StateRail.layout';
import { labelOverlaps, MEASURERS, outOfBounds, strokeCrossings, tally } from './testing';

const cases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('state').flatMap((d) => {
    const body = bodyOf(d.entity.body);
    if (body.kind !== 'state' || body.spec.phases === undefined) return [];
    return [{ name: `${ws} ${keyOf(d.entity.key)}`, spec: body.spec, graph }];
  });
});

const conditions = (spec: StateSpec) =>
  (spec.transitions ?? []).flatMap((t) => (t.condition === undefined ? [] : [t.condition]));
const vias = (spec: StateSpec) =>
  (spec.transitions ?? []).flatMap((t) => t.via.map((v) => keyOf(v)));

describe('layoutStateRail', () => {
  it('has the hard instances to test against', () => {
    expect(cases.map((c) => c.name)).toEqual(
      expect.arrayContaining([
        'redis state.rdb::rdb_child',
        'kubernetes state.apiserver::pods',
        'stripe state.payment_intents::payment_intent',
        'sqlite state.pager::file_lock',
      ]),
    );
  });

  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      for (const c of cases) {
        describe(c.name, () => {
          const g = layoutStateRail({ spec: c.spec, graph: c.graph }, measure);

          it('no two label boxes overlap', () => {
            expect(labelOverlaps(g)).toEqual([]);
          });

          it('no stroke crosses a label box', () => {
            expect(strokeCrossings(g)).toEqual([]);
          });

          it('draws every transition exactly once', () => {
            expect(g.transitions.map((t) => t.index).sort((a, b) => a - b)).toEqual(
              (c.spec.transitions ?? []).map((_, i) => i),
            );
            const refs = g.labels.flatMap((l) =>
              l.content.kind === 'ref' ? [keyOf(l.content.key)] : [],
            );
            expect(tally(refs)).toEqual(tally(vias(c.spec)));
            const notes = g.labels.flatMap((l) =>
              l.content.kind === 'text' && l.content.role === 'note' ? l.content.lines : [],
            );
            expect(tally(notes)).toEqual(tally(conditions(c.spec)));
          });

          it('names every declared state once, on the line or off it', () => {
            const placed = [...g.stations, ...g.offLine].map((s) => s.state);
            expect(tally(placed)).toEqual(tally(c.spec.phases ?? []));
          });

          it('stays within the declared width or reports a scroll width', () => {
            expect(g.width).toBeGreaterThanOrEqual(RAIL_WIDTH);
            expect(outOfBounds(g)).toEqual([]);
          });
        });
      }
    });
  }
});
