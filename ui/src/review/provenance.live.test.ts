import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historySummary, provenanceRows, shortDate } from './provenance';

const report = (path: string) => fixture(path, HistoryReport);
const runCheck = report('self/history/operation.run_check.json');

const history = (r: typeof runCheck) => {
  if (r.git.status !== 'history') {
    throw new Error('fixture has history');
  }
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
  it('preserves the engine commit order without re-sorting on the client', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) {
      throw new Error('expected at least one commit');
    }
    const value = [
      commit(seed, 3, '2026-12-01T03:00:00+00:00'),
      commit(seed, 4, '2026-11-30T22:00:00-05:00'),
      commit(seed, 2, '2026-12-01T10:00:00+09:00'),
      commit(seed, 1, ''),
    ];
    const rows = provenanceRows({ ...git, value }, 'run_check');
    expect(rows.map((r) => r.commit.short_hash[0])).toEqual(['3', '4', '2', '1']);
    expect(rows.map((r) => r.date)).toEqual(['2026-12-01', '2026-11-30', '2026-12-01', '']);
  });

  it('shows only the prior id on a rename', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) {
      throw new Error('expected at least one commit');
    }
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

describe('shortDate', () => {
  it('names the year only when it is another', () => {
    expect(shortDate('2026-12-06', 2026)).not.toContain('2026');
    expect(shortDate('2025-01-31', 2026)).toContain('2025');
  });

  it('gives every day of a year its own text, and passes through what is not a date', () => {
    const days = Array.from({ length: 365 }, (_, i) =>
      new Date(Date.UTC(2026, 0, 1 + i)).toISOString().slice(0, 10),
    );
    expect(new Set(days.map((day) => shortDate(day, 2026))).size).toBe(days.length);
    expect(shortDate('garbage', 2026)).toBe('garbage');
  });
});

describe('historySummary', () => {
  it('takes the newest commit and tallies every commit under its event', () => {
    const rows = provenanceRows(history(runCheck), 'run_check');
    const { latest, events } = historySummary(rows);
    expect(latest).toEqual({ date: rows[0]?.date, author: rows[0]?.commit.author });
    expect(events.reduce((n, [, k]) => n + k, 0)).toBe(rows.length);
    expect(events.map(([e]) => e)).toEqual(
      ['introduced', 'renamed', 'amended', 'referenced'].filter((e) =>
        rows.some((r) => r.commit.event === e),
      ),
    );
  });

  it('leaves out the date or author the newest commit lacks', () => {
    const git = history(runCheck);
    const seed = git.value[0];
    if (seed === undefined) {
      throw new Error('expected at least one commit');
    }
    const latest = (date: string, author: string) =>
      historySummary(
        provenanceRows({ ...git, value: [{ ...commit(seed, 1, date), author }] }, 'run_check'),
      ).latest;
    expect(latest('', 'alice')).toEqual({ author: 'alice' });
    expect(latest('2026-12-01T03:00:00+00:00', '')).toEqual({ date: '2026-12-01' });
  });

  it('has nothing latest without commits', () => {
    expect(historySummary([])).toEqual({ latest: undefined, events: [] });
  });
});
