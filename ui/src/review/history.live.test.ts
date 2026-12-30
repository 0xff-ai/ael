import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historyParts } from './history';

const report = (path: string) => fixture(path, HistoryReport);

describe('historyParts', () => {
  it('keeps everything when the page shows none of it', () => {
    const r = report('scenarios/active-change/history-component.rdb.json');
    const parts = historyParts(r, []);
    expect(parts.decisions).toEqual(r.governing_decisions);
    expect(parts.tradeoffs).toEqual(r.tradeoffs ?? []);
    expect(parts.assumptions).toEqual(r.assumptions);
    expect(parts.changes).toEqual(r.active_changes);
  });

  it('leaves out the entities the page already shows, by canonical key', () => {
    const r = report('self/history/component.ael_engine.json');
    const shown = (r.governing_decisions ?? []).slice(0, 2);
    const parts = historyParts(
      r,
      shown.map((d) => `${d.key.kind}.${d.key.id}`),
    );
    expect(parts.decisions).toHaveLength((r.governing_decisions ?? []).length - shown.length);
    for (const d of shown) {
      expect(parts.decisions).not.toContainEqual(d);
    }
    expect(parts.tradeoffs).toEqual(r.tradeoffs ?? []);
  });

  it("leaves out a tradeoff page's own tradeoff, drawn by its section", () => {
    const own = 'tradeoff.in_memory_rebuild_vs_incremental_cache';
    const r = report(`self/history/${own}.json`);
    expect(historyParts(r, [own]).tradeoffs).toEqual([]);
    expect(historyParts(r, []).tradeoffs).toEqual(r.tradeoffs ?? []);
  });
});
