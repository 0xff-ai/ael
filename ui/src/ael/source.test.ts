import { describe, expect, it } from 'vitest';
import { loadFullSource, SOURCE_CHUNK, sourceChunks } from './api';
import type { SourceSlice } from './schema';

/** A fake `/source` endpoint over `total` numbered lines that hands out `cap` at a time. */
function server(total: number, cap = SOURCE_CHUNK) {
  const asked: [number, number][] = [];
  const fetchSlice = async (start: number, end: number): Promise<SourceSlice> => {
    asked.push([start, end]);
    const last = Math.min(end, start + cap - 1, total);
    const lines =
      start > total ? [] : Array.from({ length: last - start + 1 }, (_, i) => `${start + i}`);
    return { file: 'src/pager.c', start, end: start > total ? start - 1 : last, total, lines };
  };
  return { asked, fetchSlice };
}

describe('sourceChunks', () => {
  it.each<[string, number, number, number | undefined, [number, number][]]>([
    [
      'plans the remaining 400-line slices up to the total',
      400,
      1000,
      undefined,
      [
        [401, 800],
        [801, 1000],
      ],
    ],
    ['plans nothing when the first slice held the whole file', 120, 120, undefined, []],
    [
      'follows the slice size it is given',
      2,
      7,
      2,
      [
        [3, 4],
        [5, 6],
        [7, 7],
      ],
    ],
  ])('%s', (_label, after, total, size, expected) => {
    expect(
      size === undefined ? sourceChunks(after, total) : sourceChunks(after, total, size),
    ).toEqual(expected);
  });
});

describe('loadFullSource', () => {
  it('learns the total from the first slice and fetches the rest in parallel', async () => {
    const { asked, fetchSlice } = server(7945);
    const source = await loadFullSource(fetchSlice);
    expect(source.lines).toHaveLength(7945);
    expect(source.lines[0]).toBe('1');
    expect(source.lines[7944]).toBe('7945');
    expect(asked[0]).toEqual([1, 400]);
    expect(asked).toHaveLength(20);
    expect(asked.at(-1)).toEqual([7601, 7945]);
  });

  it('makes one request for a short file', async () => {
    const { asked, fetchSlice } = server(12);
    expect((await loadFullSource(fetchSlice)).lines).toHaveLength(12);
    expect(asked).toEqual([[1, 400]]);
  });

  it('trusts each slice end, so a server answering short is asked again for the rest', async () => {
    const { asked, fetchSlice } = server(1000, 250);
    const source = await loadFullSource(fetchSlice);
    expect(source.lines).toEqual(Array.from({ length: 1000 }, (_, i) => `${i + 1}`));
    expect(asked[1]).toEqual([251, 500]);
  });

  it('stops when a slice makes no progress', async () => {
    const fetchSlice = async (start: number, _end: number): Promise<SourceSlice> =>
      start === 1
        ? { file: 'a.c', start, end: 2, total: 5, lines: ['1', '2'] }
        : { file: 'a.c', start, end: start - 1, total: 5, lines: [] };
    expect((await loadFullSource(fetchSlice)).lines).toEqual(['1', '2']);
  });
});
