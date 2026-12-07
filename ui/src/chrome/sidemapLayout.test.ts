import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { entitiesOf, ORDERS, orderDocument, type Section } from '../reading/order';
import { fixtureGraph } from '../testing/live';
import {
  barRoom,
  deviceRect,
  LADDER,
  rowAt,
  SIDEMAP,
  sidemapLayout,
  viewportBand,
} from './sidemapLayout';

const self = fixtureGraph('self');
const WIDTH = 56;

/** Sections as entity runs, as the shell hands them over. */
const runs = (sections: readonly Section[]): ShowEntityDetail[][] =>
  sections.flatMap((s) => {
    const own = [...(s.lead === undefined ? [] : [s.lead]), ...s.items];
    return [...(own.length > 0 ? [own] : []), ...runs(s.sections)];
  });

const groups = runs(orderDocument(self, 'layer'));
const tall = sidemapLayout(groups, { width: WIDTH, height: 2000 });

describe('sidemapLayout', () => {
  it('draws one row per entity in the Explorer order, for every order', () => {
    for (const order of ORDERS) {
      const sections = orderDocument(self, order);
      const layout = sidemapLayout(runs(sections), { width: WIDTH, height: 800 });
      expect(layout.rows.map((r) => r.key)).toEqual(
        entitiesOf(sections).map((d) => keyOf(d.entity.key)),
      );
    }
  });

  it('takes the largest rung when there is room, and spaces sections wider than rows', () => {
    expect(tall.rung).toEqual(LADDER[0]);
    const pitches = new Set(tall.rows.slice(1).map((r, i) => r.y - (tall.rows[i]?.y ?? 0)));
    expect(pitches).toEqual(
      new Set([LADDER[0].row + LADDER[0].gap, LADDER[0].row + LADDER[0].groupGap]),
    );
  });

  it('steps down the ladder until the whole document fits the column', () => {
    for (const height of [0.9, 0.7, 0.5, 0.4].map((f) => Math.round(tall.height * f))) {
      const layout = sidemapLayout(groups, { width: WIDTH, height });
      expect(layout.height, `${height}`).toBeLessThanOrEqual(height);
      expect(LADDER.indexOf(layout.rung)).toBeGreaterThan(0);
    }
  });

  it('keeps a hostile-scale spec on its smallest rung, every row a whole pixel apart', () => {
    const many = Array.from({ length: 40 }, () => groups.flat()).slice(0, 40);
    const layout = sidemapLayout(many, { width: WIDTH, height: 700 });
    expect(layout.rung).toEqual(LADDER[LADDER.length - 1]);
    expect(layout.rows).toHaveLength(many.flat().length);
  });

  it('scales bars to the busiest entity: it fills the lane, a leaf still reads as a line', () => {
    const room = barRoom(WIDTH);
    expect(Math.max(...tall.rows.map((r) => r.bar))).toBe(room);
    for (const r of tall.rows) {
      expect(Number.isInteger(r.bar)).toBe(true);
      expect(r.bar).toBeGreaterThanOrEqual(Math.round(SIDEMAP.floor * room));
      expect(r.bar).toBeLessThanOrEqual(room);
    }
  });
});

describe('rowAt', () => {
  it('hits a row over its box and finds nothing deep in a section gap', () => {
    const [first, second] = tall.rows;
    if (first === undefined || second === undefined) throw new Error('rows');
    expect(rowAt(tall, first.y)?.key).toBe(first.key);
    expect(rowAt(tall, first.y + LADDER[0].row)?.key).toBe(first.key);
    expect(rowAt(tall, second.y + 1)?.key).toBe(second.key);
    expect(rowAt(tall, 0)).toBeUndefined();
    const boundary = tall.rows.findIndex(
      (r, i) => i > 0 && r.y - (tall.rows[i - 1]?.y ?? 0) > LADDER[0].row + LADDER[0].gap,
    );
    const before = tall.rows[boundary - 1];
    if (before === undefined) throw new Error('two sections');
    expect(rowAt(tall, before.y + LADDER[0].row + LADDER[0].groupGap / 2)).toBeUndefined();
  });
});

describe('viewportBand', () => {
  it('spans the first to the last row on screen', () => {
    const [a, , c] = tall.rows;
    if (a === undefined || c === undefined) throw new Error('rows');
    expect(viewportBand(tall, new Set([a.key, c.key]))).toEqual({
      top: a.y,
      bottom: c.y + LADDER[0].row,
    });
    expect(viewportBand(tall, new Set())).toBeUndefined();
  });
});

describe('deviceRect', () => {
  it.each([1, 1.5, 2, 3])('lands rows on whole device pixels at dpr %s', (dpr) => {
    for (const r of tall.rows) {
      const rect = deviceRect(SIDEMAP.inset, r.y, SIDEMAP.lead, LADDER[0].row, dpr);
      for (const v of rect) expect(Number.isInteger(v)).toBe(true);
      expect(rect[2]).toBeGreaterThanOrEqual(1);
    }
  });
});
