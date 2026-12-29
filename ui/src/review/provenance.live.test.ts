import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historySummary, provenanceRows, shortDate } from './provenance';

const report = (path: string) => fixture(path, HistoryReport);
const runCheck = report('self/history/operation.run_check.json');

const history = (r: typeof runCheck) => {
  if (r.git.status !== 'history') throw new Error('fixture has history');
  return r.git;
};

const commit = (
  seed: NonNullable<ReturnType<typeof history>['value'][number]>,
  n: number,
  date: string,
) => ({
  ...seed,
  hash: String(n).repeat(40),
  short_hash: String(n).repeat(7),
  date,
});

describe('provenanceRows', () => {
  it('lists commits newest first, whatever the engine order', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) throw new Error('expected at least one commit');
    const value = [
      commit(seed, 1, '2026-12-01T10:00:00Z'),
      commit(seed, 2, '2026-12-03T10:00:00Z'),
      commit(seed, 3, '2026-12-02T10:00:00Z'),
      commit(seed, 4, '2026-12-04T10:00:00Z'),
    ];
    const rows = provenanceRows({ ...git, value: [...value].reverse() }, 'run_check');
    expect(rows.map((r) => r.commit.hash)).toEqual(
      provenanceRows({ ...git, value }, 'run_check').map((r) => r.commit.hash),
    );
    expect(rows.map((r) => r.date)).toEqual([
      '2026-12-04',
      '2026-12-03',
      '2026-12-02',
      '2026-12-01',
    ]);
  });

  it('orders by instant across UTC offsets, ties as the engine sent them, undated last', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) throw new Error('expected at least one commit');
    const value = [
      commit(seed, 1, ''),
      commit(seed, 2, '2026-12-01T10:00:00+09:00'),
      commit(seed, 3, '2026-12-01T03:00:00+00:00'),
      commit(seed, 4, '2026-11-30T22:00:00-05:00'),
    ];
    const rows = provenanceRows({ ...git, value }, 'run_check');
    expect(rows.map((r) => r.commit.short_hash[0])).toEqual(['3', '4', '2', '1']);
  });

  it('shows only the prior id on a rename', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) throw new Error('expected at least one commit');
    const current = 'run_check';
    const prior = 'check_drift';
    const value = [{ ...seed, event: 'renamed' as const, matched_names: [current, prior] }];
    expect(provenanceRows({ ...git, value }, current).map((row) => row.formerly)).toEqual([prior]);
  });

  it('names nothing when the commit matched only the current id', () => {
    const tradeoff = report('self/history/tradeoff.in_memory_rebuild_vs_incremental_cache.json');
    const rows = provenanceRows(history(tradeoff), 'in_memory_rebuild_vs_incremental_cache');
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.every((r) => r.formerly === undefined)).toBe(true);
  });
});

describe('shortDate and historySummary', () => {
  it('reads the month and day off the string, with the year only when it is another', () => {
    expect(shortDate('2026-12-06', 2026)).toBe('Dec 6');
    expect(shortDate('2025-01-31', 2026)).toBe('Jan 31, 2025');
    expect(shortDate('garbage', 2026)).toBe('garbage');
  });
  it('says how many changes, the latest and by whom, and tallies the events', () => {
    const rows = provenanceRows(history(runCheck), 'run_check');
    const year = Number(rows[0]?.date.slice(0, 4));
    const s = historySummary(rows, year);
    expect(s.count).toBe(rows.length === 1 ? '1 change' : `${rows.length} changes`);
    expect(s.latest).toBe(
      `latest ${shortDate(rows[0]?.date ?? '', year)} by ${rows[0]?.commit.author}`,
    );
    expect(s.events.reduce((n, [, k]) => n + k, 0)).toBe(rows.length);
    expect(s.events.map(([e]) => e)).toEqual(
      ['introduced', 'renamed', 'amended', 'referenced'].filter((e) =>
        rows.some((r) => r.commit.event === e),
      ),
    );
  });

  it('says one change in the singular, and nothing latest without commits', () => {
    const rows = provenanceRows(history(runCheck), 'run_check').slice(0, 1);
    expect(historySummary(rows, 2026).count).toBe('1 change');
    expect(historySummary([], 2026)).toEqual({ count: '0 changes', events: [] });
  });
});
