import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historyParts } from './history';

const report = (path: string) => fixture(path, HistoryReport);

describe('historyParts', () => {
  it('keeps everything when the page shows none of it', () => {
    const historyReport = report('scenarios/active-change/history-component.rdb.json');
    const parts = historyParts(historyReport, []);
    expect(parts.decisions).toEqual(historyReport.governing_decisions);
    expect(parts.tradeoffs).toEqual(historyReport.tradeoffs ?? []);
    expect(parts.assumptions).toEqual(historyReport.assumptions);
    expect(parts.changes).toEqual(historyReport.active_changes);
  });

  it('leaves out the entities the page already shows, by canonical key', () => {
    const historyReport = report('self/history/component.ael_engine.json');
    const shown = (historyReport.governing_decisions ?? []).slice(0, 2);
    const parts = historyParts(
      historyReport,
      shown.map((d) => `${d.key.kind}.${d.key.id}`),
    );
    expect(parts.decisions).toHaveLength(
      (historyReport.governing_decisions ?? []).length - shown.length,
    );
    for (const decision of shown) {
      expect(parts.decisions).not.toContainEqual(decision);
    }
    expect(parts.tradeoffs).toEqual(historyReport.tradeoffs ?? []);
  });

  it("leaves out a tradeoff page's own tradeoff, drawn by its section", () => {
    const own = 'tradeoff.in_memory_rebuild_vs_incremental_cache';
    const historyReport = report(`self/history/${own}.json`);
    expect(historyParts(historyReport, [own]).tradeoffs).toEqual([]);
    expect(historyParts(historyReport, []).tradeoffs).toEqual(historyReport.tradeoffs ?? []);
  });
});
