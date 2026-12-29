import { expect, it, vi } from 'vitest';
import { cached } from './cache';

it.each([3, 64])('keeps the %i most recently read promises', async (max) => {
  const load = vi.fn(async (key: number) => key);
  const read = cached(load, max === 64 ? undefined : max);
  for (let i = 0; i < 1000; i++) {
    await read(i);
  }
  const oldest = read(1000 - max);
  await read(1000);
  expect(read(1000 - max)).toBe(oldest);
  expect(load).toHaveBeenCalledTimes(1001);
  await read(1001 - max);
  expect(load).toHaveBeenCalledTimes(1002);
});
it('evicts missing reads but not replacements of rejected reads', async () => {
  const stale = Promise.withResolvers<string>();
  const load = vi.fn(async (key: string) => key || undefined).mockReturnValueOnce(stale.promise);
  const read = cached(load, 1);
  const first = read('a');
  expect(read('a')).toBe(first);
  await read('');
  await read('');
  const fresh = read('a');
  stale.reject(Error('late'));
  await expect(first).rejects.toThrow('late');
  expect(read('a')).toBe(fresh);
  expect(load).toHaveBeenCalledTimes(4);
});
