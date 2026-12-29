import { describe, expect, it } from 'vitest';
import { jsonlChunks } from './jsonl';

const file = (records: readonly object[], header: object = {}) =>
  [{ format: 'ael-workbench', version: 1, records: records.length, ...header }, ...records]
    .map((record) => `${JSON.stringify(record)}\n`)
    .join('');

describe('an exported data file', () => {
  it('answers chunks by name, and undefined for one it does not hold', () => {
    const read = jsonlChunks(file([{ path: 'w/self/git', data: { dirty: false } }]));
    expect(read('w/self/git')).toEqual({ dirty: false });
    expect(read('w/self/map')).toBeUndefined();
  });

  it("puts an entity's pooled lists and texts back, from its own workspace's pool", () => {
    const pooled = { context: { markdown: { $lines: [0, 1, 0] }, roots: { $list: [2] } }, n: 1 };
    const read = jsonlChunks(
      file([
        { path: 'w/a/entity/0', data: pooled },
        { path: 'w/a/pool', data: ['x', '', { $list: [9] }] },
        { path: 'w/b/entity/0', data: { essential: { $list: [0] } } },
        { path: 'w/b/pool', data: ['other'] },
      ]),
    );
    // Pooled values are literal: one that looks like a reference is data.
    expect(read('w/a/entity/0')).toEqual({
      context: { markdown: 'x\n\nx', roots: [{ $list: [9] }] },
      n: 1,
    });
    expect(read('w/b/entity/0')).toEqual({ essential: ['other'] });
  });

  it.each([
    ['another file', '{"hello":1}\n'],
    ['a page served in its place', '<!doctype html>'],
    ['a later version', file([], { version: 2 })],
    ['a truncated file', file([{ path: 'a', data: 1 }], { records: 2 })],
    ['a line without a name', file([{ data: 1 }])],
  ])('refuses %s', (_name, text) => {
    expect(() => jsonlChunks(text)).toThrow(expect.objectContaining({ code: 'invalid_response' }));
  });

  it('refuses a reference outside the pool', () => {
    const read = jsonlChunks(
      file([
        { path: 'w/a/entity/0', data: { essential: { $list: [3] } } },
        { path: 'w/a/pool', data: [] },
      ]),
    );
    expect(() => read('w/a/entity/0')).toThrow(
      expect.objectContaining({ code: 'invalid_response' }),
    );
  });
});
