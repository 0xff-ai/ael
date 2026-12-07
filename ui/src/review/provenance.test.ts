import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historySummary, provenanceRows, shortDate } from './provenance';

const report = (path: string) => fixture(path, HistoryReport);
const runCheck = report('self/history/operation.ael_engine.run_check.json');
const engine = report('self/history/component.ael_engine.json');

const history = (r: typeof runCheck) => {
  if (r.git.status !== 'history') throw new Error('fixture has history');
  return r.git;
};

describe('provenanceRows', () => {
  it('lists commits newest first even when the engine order is reversed', () => {
    const git = history(runCheck);
    expect(git.value.length).toBeGreaterThanOrEqual(1);
    const seed = git.value[0];
    if (seed === undefined) throw new Error('expected at least one commit');
    const multi =
      git.value.length >= 4
        ? git
        : {
            ...git,
            value: [
              {
                ...seed,
                hash: 'a'.repeat(40),
                short_hash: 'aaaaaaa',
                date: '2026-12-01T10:00:00Z',
              },
              {
                ...seed,
                hash: 'b'.repeat(40),
                short_hash: 'bbbbbbb',
                date: '2026-12-03T10:00:00Z',
              },
              {
                ...seed,
                hash: 'c'.repeat(40),
                short_hash: 'ccccccc',
                date: '2026-12-02T10:00:00Z',
              },
              {
                ...seed,
                hash: 'd'.repeat(40),
                short_hash: 'ddddddd',
                date: '2026-12-04T10:00:00Z',
              },
            ],
          };
    const reversed = { ...multi, value: [...multi.value].reverse() };
    const rows = provenanceRows(reversed, 'ael_engine::run_check');
    const direct = provenanceRows(multi, 'ael_engine::run_check');
    expect(rows.map((r) => r.commit.hash)).toEqual(direct.map((r) => r.commit.hash));
    for (let i = 1; i < rows.length; i++) {
      expect(rows[i - 1]?.date.localeCompare(rows[i]?.date ?? '')).toBeGreaterThanOrEqual(0);
    }
    expect(rows.every((r) => /^\d{4}-\d{2}-\d{2}$/.test(r.date))).toBe(true);
  });

  it('names the matched names that differ from the current id', () => {
    const runRows = provenanceRows(history(runCheck), 'ael_engine::run_check');
    expect(runRows.some((r) => r.formerly?.includes('check_drift'))).toBe(true);
    expect(runRows.every((r) => !(r.formerly ?? '').includes('ael_engine::run_check'))).toBe(true);

    const engineRows = provenanceRows(history(engine), 'ael_engine');
    expect(engineRows.some((r) => r.formerly?.includes('drift'))).toBe(true);
    expect(engineRows.every((r) => !(r.formerly ?? '').includes('ael_engine'))).toBe(true);
  });

  it('names nothing when the commit matched only the current id', () => {
    const decision = report('self/history/decision.six_crate_workspace.json');
    const rows = provenanceRows(history(decision), 'six_crate_workspace');
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.every((r) => r.formerly === undefined)).toBe(true);
  });
});

describe('shortDate', () => {
  it('reads the month and day off the string, with the year only when it is another', () => {
    expect(shortDate('2026-12-06', 2026)).toBe('Dec 6');
    expect(shortDate('2025-01-31', 2026)).toBe('Jan 31, 2025');
    expect(shortDate('garbage', 2026)).toBe('garbage');
  });
});

describe('historySummary', () => {
  it('says how many changes, the latest and by whom, and tallies the events', () => {
    const rows = provenanceRows(history(runCheck), 'ael_engine::run_check');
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
    const rows = provenanceRows(history(runCheck), 'ael_engine::run_check').slice(0, 1);
    expect(historySummary(rows, 2026).count).toBe('1 change');
    expect(historySummary([], 2026)).toEqual({ count: '0 changes', events: [] });
  });
});
