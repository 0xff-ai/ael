import { describe, expect, it } from 'vitest';
import { titleOf } from '../ael/title';
import { spreadOf } from '../app/subjects/Monograph';
import { fixtureGraph } from '../testing/live';
import { placementOf } from './passage';
import { relationGroups } from './relations';
import { estimateHeight, searchText } from './window';

const redis = fixtureGraph('redis');
const bgsave = (() => {
  const d = redis.get('operation.rdb::bgsave_cmd');
  if (d === undefined) throw new Error('operation.rdb::bgsave_cmd');
  return d;
})();

describe('searchText', () => {
  it('holds the title, the statement and every relation line a placeholder stands for', () => {
    const text = searchText(bgsave, redis, true, placementOf('full'));
    expect(text).toContain(titleOf(bgsave.entity).text);
    if (bgsave.entity.statement !== '') expect(text).toContain(bgsave.entity.statement);
    const incoming = relationGroups(bgsave).filter((g) => g.dir === 'in');
    expect(incoming.length).toBeGreaterThan(0);
    for (const g of [...relationGroups(bgsave), ...incoming]) expect(text).toContain(g.verb);

    // The margin shows incoming relations instead: the placeholder leaves them out.
    const withoutIncoming = searchText(bgsave, redis, false, placementOf('full'));
    for (const g of incoming) expect(withoutIncoming).not.toContain(`${g.verb} `);
  });
});

describe('estimateHeight', () => {
  it('grows as the column narrows, as relation lines are added and for a lead', () => {
    const wide = estimateHeight(bgsave, redis, 640, false, false);
    expect(estimateHeight(bgsave, redis, 360, false, false)).toBeGreaterThan(wide);
    expect(estimateHeight(bgsave, redis, 640, true, false)).toBeGreaterThan(wide);
    expect(estimateHeight(bgsave, redis, 640, false, true)).toBeGreaterThan(wide);
  });
});

describe('spreadOf', () => {
  it('centres the spread, giving up the air, then the margin, then the measure', () => {
    const wide = spreadOf(1584, true);
    expect(wide).toMatchObject({ text: 640, margin: 360 });
    // Even air either side of text, gutter and margin.
    const right = 1584 - wide.left - (wide.text + 32 + wide.margin);
    expect(Math.abs(wide.left - right)).toBeLessThanOrEqual(1);

    const narrow = spreadOf(944, true);
    expect(narrow.text).toBeLessThan(wide.text);
    expect(narrow.margin).toBeLessThan(wide.margin);
    expect(spreadOf(864, true).text).toBeLessThan(narrow.text);

    const noMargin = spreadOf(764, false);
    expect(noMargin.margin).toBe(0);
    expect(noMargin.left).toBe(Math.floor((764 - noMargin.text) / 2));
  });
});
