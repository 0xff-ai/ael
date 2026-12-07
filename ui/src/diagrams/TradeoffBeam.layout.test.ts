import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { fixtureGraph } from '../testing/live';
import { BEAM_WIDTH, layoutTradeoffBeam } from './TradeoffBeam.layout';
import {
  GRAPH_WORKSPACES,
  labelOverlaps,
  MEASURERS,
  outOfBounds,
  strokeCrossings,
  tally,
} from './testing';

const cases = GRAPH_WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('tradeoff').flatMap((d) =>
    (d.tradeoffs ?? []).map((tradeoff) => ({
      name: `${ws} ${keyOf(tradeoff.key)}`,
      tradeoff,
      graph,
    })),
  );
});

describe('layoutTradeoffBeam', () => {
  it('has the fixtures’ tradeoffs', () => {
    expect(cases.length).toBeGreaterThan(0);
  });

  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      for (const c of cases) {
        describe(c.name, () => {
          const g = layoutTradeoffBeam(c, measure);
          const sides = c.tradeoff.sides ?? [];

          it('no two label boxes overlap and no stroke crosses one', () => {
            expect(labelOverlaps(g)).toEqual([]);
            expect(strokeCrossings(g)).toEqual([]);
          });

          it('stays within the declared width or reports a scroll width', () => {
            expect(g.width).toBeGreaterThanOrEqual(BEAM_WIDTH);
            if (name !== 'wide') expect(g.width).toBe(BEAM_WIDTH);
            expect(outOfBounds(g)).toEqual([]);
          });

          it('puts each side once on its own side of the fulcrum', () => {
            expect(g.sides.map((s) => s.index).sort()).toEqual(sides.map((_, i) => i));
            for (const s of g.sides) {
              const side = sides[s.index];
              expect(s.item.content.kind === 'ref' && keyOf(s.item.content.key)).toBe(
                side && keyOf(side.item),
              );
              if (side?.direction === 'improves') {
                expect(s.box.x + s.box.w).toBeLessThanOrEqual(g.fulcrum.x);
              } else {
                expect(s.box.x).toBeGreaterThanOrEqual(g.fulcrum.x + g.fulcrum.w);
              }
              expect(
                tally(
                  s.measures.flatMap((l) =>
                    l.content.kind === 'ref' ? [keyOf(l.content.key)] : [],
                  ),
                ),
              ).toEqual(tally((side?.measures ?? []).map(keyOf)));
            }
          });
        });
      }
    });
  }
});
