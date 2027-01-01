import { describe, expect, it } from 'vitest';
import { titleOf } from '../ael/title';
import { DENSITIES } from '../document/fields';
import { fixtureGraph } from '../testing/live';
import { passage } from './passage';
import { estimateHeight, searchText } from './window';

const redis = fixtureGraph('redis');
const bgsave = redis.get('operation.bgsave_cmd');
expect.assert(bgsave !== undefined, 'redis has operation.bgsave_cmd');

describe('searchText', () => {
  it.each(DENSITIES)('holds the title, the statement and every field written at %s', (density) => {
    const { entity } = bgsave;
    const [title, statement, ...rows] = searchText(bgsave, redis, density).split('\n');
    expect([title, statement]).toEqual([titleOf(entity).text, entity.statement]);
    const fields = passage(bgsave, density);
    expect(rows).toHaveLength(fields.length);
    for (const [i, { label, group }] of fields.entries()) {
      const row = rows[i] ?? '';
      expect(row.startsWith(label), `${label}: ${row}`).toBe(true);
      const names = (group?.refs ?? []).map((key) => redis.get(key)?.entity.title ?? '');
      expect(names.filter((name) => !row.includes(name))).toEqual([]);
    }
  });
});

describe('estimateHeight', () => {
  it('grows as the column narrows, as the text writes more and for a lead', () => {
    const at = (width: number, density: (typeof DENSITIES)[number] = 'prose', lead = false) =>
      estimateHeight(bgsave, redis, density, width, lead);
    expect(at(360)).toBeGreaterThan(at(640));
    expect(at(640)).toBeGreaterThan(at(640, 'headline'));
    expect(at(640, 'full')).toBeGreaterThan(at(640));
    expect(at(640, 'prose', true)).toBeGreaterThan(at(640));
  });
});
