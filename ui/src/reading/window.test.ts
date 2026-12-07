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
    for (const g of relationGroups(bgsave)) expect(text).toContain(g.verb);
  });

  it('leaves out incoming relations when the margin shows them instead', () => {
    const incoming = relationGroups(bgsave).filter((g) => g.dir === 'in');
    expect(incoming.length).toBeGreaterThan(0);
    const text = searchText(bgsave, redis, false, placementOf('full'));
    for (const g of incoming) expect(text).not.toContain(`${g.verb} `);
  });
});

describe('estimateHeight', () => {
  it('grows as the column narrows and as relation lines are added', () => {
    const wide = estimateHeight(bgsave, redis, 640, false, false);
    const narrow = estimateHeight(bgsave, redis, 360, false, false);
    const all = estimateHeight(bgsave, redis, 640, true, false);
    expect(narrow).toBeGreaterThan(wide);
    expect(all).toBeGreaterThan(wide);
  });

  it('gives a lead its heading-size title', () => {
    expect(estimateHeight(bgsave, redis, 640, false, true)).toBeGreaterThan(
      estimateHeight(bgsave, redis, 640, false, false),
    );
  });
});

describe('spreadOf', () => {
  it('centres the full spread with even air on a wide page', () => {
    const s = spreadOf(1584, true);
    expect(s).toMatchObject({ text: 640, margin: 360 });
    const right = 1584 - s.left - (s.text + 32 + s.margin);
    expect(Math.abs(s.left - right)).toBeLessThanOrEqual(1);
  });

  it('gives up the air, then the margin, then the measure as the page narrows', () => {
    expect(spreadOf(1104, true)).toMatchObject({ text: 640, margin: 360, left: 36 });
    expect(spreadOf(944, true)).toMatchObject({ text: 584, margin: 280, left: 36 });
    expect(spreadOf(864, true)).toMatchObject({ text: 504, margin: 280, left: 36 });
  });

  it('centres the measure alone when there is no margin', () => {
    const s = spreadOf(764, false);
    expect(s.text).toBe(640);
    expect(s.left).toBe(62);
  });
});
