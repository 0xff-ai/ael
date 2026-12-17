import { describe, expect, it } from 'vitest';
import { titleOf } from '../ael/title';
import { marginOf } from '../app/subjects/Monograph';
import { fixtureGraph } from '../testing/live';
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
    const text = searchText(bgsave, redis, true, 'full');
    expect(text).toContain(titleOf(bgsave.entity).text);
    if (bgsave.entity.statement !== '') expect(text).toContain(bgsave.entity.statement);
    const incoming = relationGroups(bgsave).filter((g) => g.dir === 'in');
    expect(incoming.length).toBeGreaterThan(0);
    for (const g of [...relationGroups(bgsave), ...incoming]) expect(text).toContain(g.verb);

    // The margin shows incoming relations instead: the placeholder leaves them out.
    const withoutIncoming = searchText(bgsave, redis, false, 'full');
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

describe('marginOf', () => {
  it('keeps the margin full width until the text would go under its least, then narrows it', () => {
    expect(marginOf(1584)).toBe(360);
    expect(marginOf(944)).toBe(348);
    expect(marginOf(876)).toBe(280);
    expect(marginOf(600)).toBe(280);
  });
});
