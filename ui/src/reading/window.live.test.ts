import { describe, expect, it } from 'vitest';
import { titleOf } from '../ael/title';
import { GAP, MARGIN_AT, spreadOf } from '../app/subjects/Monograph';
import { fixtureGraph } from '../testing/live';
import { relationGroups } from './relations';
import { estimateHeight, searchText } from './window';

const redis = fixtureGraph('redis');
const bgsave = redis.get('operation.bgsave_cmd');
expect.assert(bgsave !== undefined, 'redis has operation.bgsave_cmd');

describe('searchText', () => {
  it('holds the title, the statement and every relation line a placeholder stands for', () => {
    const text = searchText(bgsave, redis, true, 'full');
    expect(text).toContain(titleOf(bgsave.entity).text);
    if (bgsave.entity.statement !== '') {
      expect(text).toContain(bgsave.entity.statement);
    }
    const incoming = relationGroups(bgsave).filter((g) => g.dir === 'in');
    expect(incoming.length).toBeGreaterThan(0);
    const verbs = relationGroups(bgsave).map((group) => group.verb);
    expect(verbs.filter((verb) => !text.includes(verb))).toEqual([]);

    // The margin shows incoming relations instead: the placeholder leaves them out.
    const withoutIncoming = searchText(bgsave, redis, false, 'full');
    const incomingVerbs = incoming.map((group) => group.verb);
    expect(incomingVerbs.filter((verb) => withoutIncoming.includes(`${verb} `))).toEqual([]);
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
  const at = (width: number) => ({ width, ...spreadOf(width, true) });
  // Narrow to wide, from the narrowest page that still shows the margin.
  const pages = Array.from({ length: 160 }, (_, i) => at(MARGIN_AT + i * 8));
  const [narrowest] = pages;
  const widest = pages.at(-1);
  expect.assert(narrowest !== undefined && widest !== undefined, 'there are pages to compare');

  it('keeps text, gutter and margin on the page, and centres them where there is air', () => {
    for (const { width, left, text, margin } of pages) {
      const right = width - left - (text + GAP + margin);
      expect(left).toBeGreaterThan(0);
      expect(right, `${width}`).toBeGreaterThanOrEqual(0);
      if (left > narrowest.left) {
        expect(Math.abs(left - right)).toBeLessThanOrEqual(1);
      }
    }
    const alone = spreadOf(MARGIN_AT, false);
    expect(alone.margin).toBe(0);
    expect(Math.abs(MARGIN_AT - alone.text - 2 * alone.left)).toBeLessThanOrEqual(1);
  });

  it('gives up the air, then the margin, then the measure as the page narrows', () => {
    expect(narrowest.text).toBeLessThan(widest.text);
    expect(narrowest.margin).toBeLessThan(widest.margin);
    for (const page of pages) {
      if (page.margin < widest.margin) {
        expect(page.left).toBe(narrowest.left);
      }
      if (page.text < widest.text) {
        expect(page.margin).toBe(narrowest.margin);
      }
    }
  });
});
