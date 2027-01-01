import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { entitiesOf, holdersOf, ORDERS, orderDocument } from '../reading/order';
import { fixtureGraph } from '../testing/live';
import {
  barRoom,
  deviceRect,
  LADDER,
  rowAt,
  SIDEMAP,
  sidemapGroups,
  sidemapLayout,
  viewportBand,
} from './sidemapLayout';

const self = fixtureGraph('self');
const WIDTH = 56;

const groups = sidemapGroups(orderDocument(self, 'layer'));
const tall = sidemapLayout(groups, { width: WIDTH, height: 2000 });

describe('sidemapLayout', () => {
  it('draws one row per entity in the Explorer order, for every order', () => {
    for (const order of ORDERS) {
      const sections = orderDocument(self, order);
      const layout = sidemapLayout(sidemapGroups(sections), { width: WIDTH, height: 800 });
      expect(layout.rows.map((r) => r.key)).toEqual(
        entitiesOf(sections).map((d) => keyOf(d.entity.key)),
      );
    }
  });

  it('takes the largest rung with room, spacing sections wider than rows, else steps down', () => {
    expect(tall.rung).toEqual(LADDER[0]);
    const pitches = new Set(tall.rows.slice(1).map((r, i) => r.y - (tall.rows[i]?.y ?? 0)));
    expect(pitches).toEqual(
      new Set([LADDER[0].row + LADDER[0].gap, LADDER[0].row + LADDER[0].groupGap]),
    );
    // A spec too tall for the column steps down until the whole document fits.
    for (const height of [0.9, 0.7, 0.5, 0.4].map((f) => Math.round(tall.height * f))) {
      const layout = sidemapLayout(groups, { width: WIDTH, height });
      expect(layout.height, `${height}`).toBeLessThanOrEqual(height);
      expect(LADDER.indexOf(layout.rung)).toBeGreaterThan(0);
    }
  });

  it('scales bars to the busiest entity: it fills the lane, a leaf still reads as a line', () => {
    const room = barRoom(WIDTH);
    expect(Math.max(...tall.rows.map((r) => r.bar))).toBe(room);
    for (const row of tall.rows) {
      expect(row.bar).toBe(Math.round(row.bar));
      expect(row.bar).toBeGreaterThanOrEqual(Math.round(SIDEMAP.floor * room));
      expect(row.bar).toBeLessThanOrEqual(room);
    }
  });
});

describe('sidemapGroups', () => {
  it('keeps a component and all it holds in one run, each level a step in', () => {
    const sections = orderDocument(self, 'component');
    const runs = sidemapGroups(sections);
    for (const section of sections) {
      if (section.lead === undefined) {
        continue;
      }
      const held = entitiesOf([section]).map((d) => keyOf(d.entity.key));
      const run = runs.find((entries) =>
        entries.some(({ detail }) => keyOf(detail.entity.key) === held[0]),
      );
      const keys = run?.map(({ detail }) => keyOf(detail.entity.key)) ?? [];
      expect(held.length > 1 ? keys : keys.filter((key) => key === held[0])).toEqual(held);
    }
    for (const { detail, depth } of runs.flat()) {
      expect(depth).toBe(holdersOf(self, keyOf(detail.entity.key)).length);
    }
  });
});

describe('rowAt and viewportBand', () => {
  it('hits a row over its box and finds nothing deep in a section gap', () => {
    const [first, second] = tall.rows;
    expect.assert(first !== undefined && second !== undefined, 'the sidemap has two rows');
    expect(rowAt(tall, first.y)?.key).toBe(first.key);
    expect(rowAt(tall, first.y + LADDER[0].row)?.key).toBe(first.key);
    expect(rowAt(tall, second.y + 1)?.key).toBe(second.key);
    expect(rowAt(tall, 0)).toBeUndefined();
    const boundary = tall.rows.findIndex(
      (r, i) => i > 0 && r.y - (tall.rows[i - 1]?.y ?? 0) > LADDER[0].row + LADDER[0].gap,
    );
    const before = tall.rows[boundary - 1];
    expect.assert(before !== undefined, 'the sidemap has two sections');
    expect(rowAt(tall, before.y + LADDER[0].row + LADDER[0].groupGap / 2)).toBeUndefined();
    // The band spans the first to the last row on screen.
    const [topRow, , bottomRow] = tall.rows;
    expect.assert(topRow !== undefined && bottomRow !== undefined, 'the sidemap has three rows');
    expect(viewportBand(tall, new Set([topRow.key, bottomRow.key]))).toEqual({
      top: topRow.y,
      bottom: bottomRow.y + LADDER[0].row,
    });
    expect(viewportBand(tall, new Set())).toBeUndefined();
  });
});

describe('deviceRect', () => {
  it.each([1, 1.5, 2, 3])('lands rows on whole device pixels at dpr %s', (dpr) => {
    for (const row of tall.rows) {
      const rect = deviceRect(SIDEMAP.inset, row.y, SIDEMAP.lead, LADDER[0].row, dpr);
      expect(rect).toEqual(rect.map(Math.round));
      expect(rect[2]).toBeGreaterThanOrEqual(1);
    }
  });
});
