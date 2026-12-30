import { describe, expect, it } from 'vitest';
import type { SourceSlice } from './schema';
import type { LineRange } from './source';
import {
  loadFullSource,
  normalizeSourcePath,
  SOURCE_CHUNK,
  SourceSliceError,
  sourceChunks,
} from './source';
import { readLiveQuery } from './transport';

function server(total: number, cap = SOURCE_CHUNK, file = 'src/pager.c') {
  const asked: [number, number][] = [];
  const load = { inFlight: 0, peak: 0 };
  const fetchSlice = async (start: number, end: number): Promise<SourceSlice> => {
    asked.push([start, end]);
    load.inFlight += 1;
    load.peak = Math.max(load.peak, load.inFlight);
    await Promise.resolve();
    load.inFlight -= 1;
    const last = Math.min(end, start + cap - 1, total);
    const lines =
      start > total ? [] : Array.from({ length: last - start + 1 }, (_, i) => `${start + i}`);
    return { file, start, end: start > total ? start - 1 : last, total, lines };
  };
  return { asked, load, fetchSlice };
}

describe('sourceChunks', () => {
  it.each<[string, number, number, number | undefined, LineRange[]]>([
    [
      'plans the remaining 400-line slices up to the total',
      400,
      1000,
      undefined,
      [
        { start: 401, end: 800 },
        { start: 801, end: 1000 },
      ],
    ],
    ['plans nothing when the first slice held the whole file', 120, 120, undefined, []],
    [
      'follows the slice size it is given',
      2,
      7,
      2,
      [
        { start: 3, end: 4 },
        { start: 5, end: 6 },
        { start: 7, end: 7 },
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

  it.each([undefined, 2])('bounds parallel reads at %s with short slices', async (limit) => {
    const { asked, load, fetchSlice } = server(4000, 40);
    const result = await loadFullSource(fetchSlice, undefined, limit);
    expect(asked[1]).toEqual([41, 80]);
    expect(asked).toHaveLength(100);
    expect(load.peak).toBe(limit ?? 6);
    expect(result.lines).toEqual(Array.from({ length: 4000 }, (_, i) => String(i + 1)));
  });
  it('accepts empty files', async () =>
    expect((await loadFullSource(server(0).fetchSlice)).lines).toEqual([]));
  it('fills only the missing suffix when a later slice is short', async () => {
    const { fetchSlice, asked } = server(8, 3);
    const source = await loadFullSource((start, end) => fetchSlice(start, start === 4 ? 4 : end));
    expect(source.lines).toEqual(['1', '2', '3', '4', '5', '6', '7', '8']);
    expect(asked.at(-1)).toEqual([5, 6]);
  });

  it.each<[number, Partial<SourceSlice>]>([
    [1, { end: 0, lines: [] }],
    [3, { file: 'other' }],
    [3, { total: 5 }],
    [3, { start: 2, lines: ['2', '3', '4'] }],
    [3, { end: 2, lines: [] }],
    [3, { end: 2 }],
    [3, { lines: ['3'] }],
    [3, { end: 5, lines: ['3', '4', '5'] }],
  ])('stops scheduling on slice %i with %j', async (at, invalid) => {
    const { fetchSlice, asked } = server(40, 2);
    const read = loadFullSource(async (start, end) => {
      const slice = await fetchSlice(start, end);
      return start === at ? { ...slice, ...invalid } : slice;
    });
    await expect(read).rejects.toThrow(SourceSliceError);
    expect(asked).toHaveLength(at === 1 ? 1 : 7);
  });
  const path = 'src/q.rs';
  const aliases = ['./src/q.rs', '././src/q.rs', './/src/q.rs', 'src\\q.rs', '.\\src\\q.rs'];
  it.each(aliases)('reads %s', async (file) => {
    const { fetchSlice, asked } = server(900, SOURCE_CHUNK, path);
    const get = async (url: string) => {
      const params = new URL(url, 'http://x').searchParams;
      expect(params.get('file')).toBe(path);
      return fetchSlice(Number(params.get('start')), Number(params.get('end')));
    };
    const source = await readLiveQuery(get, 'demo', { kind: 'fullSource', file });
    expect(asked).toHaveLength(3);
    expect(source.lines).toHaveLength(900);
  });
  it.each([
    ['./src/q.rs', 'other.rs'],
    ['./src/q.rs', 'q.rs'],
    ['/src/q.rs', 'src/q.rs'],
  ])('rejects %j answered as %j', async (file, answered) => {
    const { fetchSlice } = server(10, SOURCE_CHUNK, answered);
    const read = readLiveQuery(() => fetchSlice(1, 10), 'demo', { kind: 'fullSource', file });
    await expect(read).rejects.toThrow(SourceSliceError);
  });
});

it.each([
  ['src/q.rs', 'src/q.rs'],
  ['./src/q.rs', 'src/q.rs'],
  ['.//src/q.rs', 'src/q.rs'],
  ['src\\nested\\q.rs', 'src/nested/q.rs'],
  ['./.ael/system.k', '.ael/system.k'],
  ['src/../q.rs', 'src/../q.rs'],
  ['/etc/passwd', '/etc/passwd'],
  ['\\etc\\passwd', '\\etc\\passwd'],
])('names %j as %j', (raw, expected) => {
  expect(normalizeSourcePath(raw)).toBe(expected);
});
