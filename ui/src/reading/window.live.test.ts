import { describe, expect, it } from 'vitest';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { estimateHeight, searchText } from './window';

const all = WORKSPACES.flatMap((ws) => fixtureGraph(ws).all);

describe('searchText', () => {
  it('holds the statement of every entity, and the rationale of a decision alone', () => {
    for (const detail of all) {
      const { key, statement, rationale = '' } = detail.entity;
      const text = searchText(detail);
      expect(text).toContain(statement);
      if (rationale !== '') {
        expect(text.includes(rationale), key.id).toBe(key.kind === 'decision');
      }
    }
  });
});

describe('estimateHeight', () => {
  it('grows as the column narrows, for a lead and with a rationale', () => {
    const decision = all.find(
      ({ entity }) => entity.key.kind === 'decision' && (entity.rationale ?? '') !== '',
    );
    expect.assert(decision !== undefined, 'the fixtures have a decision with a rationale');
    const bare = { ...decision, entity: { ...decision.entity, rationale: undefined } };
    const wide = estimateHeight(decision, 640, false);
    expect(estimateHeight(decision, 360, false)).toBeGreaterThan(wide);
    expect(estimateHeight(decision, 640, true)).toBeGreaterThan(wide);
    expect(estimateHeight(bare, 640, false)).toBeLessThan(wide);
  });
});
