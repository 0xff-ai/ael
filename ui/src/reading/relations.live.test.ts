import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { incomingLabel, outgoingLabel } from '../ael/labels';
import { CORE_EDGE_RELS } from '../ael/schema';
import { fixtureGraph } from '../testing/live';
import { relationGroups } from './relations';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');

describe('relationGroups', () => {
  it('keeps every edge once, grouped by direction and relation', () => {
    for (const graph of [self, redis]) {
      for (const detail of graph.all) {
        const groups = relationGroups(detail);
        for (const { id, dir, rel, verb } of groups) {
          expect(id).toBe(`${dir}.${rel}`);
          expect(verb).toBe(dir === 'in' ? incomingLabel(rel) : outgoingLabel(rel));
        }
        const shown = groups.flatMap((g) => g.refs.map((k) => `${g.id} ${keyOf(k)}`));
        const edges = new Set([
          ...(detail.outgoing ?? []).map((e) => `out.${e.rel} ${keyOf(e.dst)}`),
          ...(detail.incoming ?? []).map((e) => `in.${e.rel} ${keyOf(e.src)}`),
        ]);
        expect(shown.sort()).toEqual(Array.from(edges).sort());
      }
    }
  });

  it('never names a relation the same from both ends', () => {
    for (const rel of CORE_EDGE_RELS) {
      expect(outgoingLabel(rel), rel).not.toBe(incomingLabel(rel));
    }
  });
});
