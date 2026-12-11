import { describe, expect, it } from 'vitest';
import { HistoryReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { historyParts } from './history';

const report = (path: string) => fixture(path, HistoryReport);
const ids = (p: ReturnType<typeof historyParts>) => ({
  decisions: p.decisions.map((d) => d.key.id),
  tradeoffs: p.tradeoffs.map((t) => t.key.id),
  assumptions: p.assumptions.map((a) => a.key.id),
  changes: p.changes.map((c) => c.id),
});

describe('historyParts', () => {
  it('keeps everything when the page shows none of it', () => {
    expect(
      ids(historyParts(report('scenarios/active-change/history-component.rdb.json'), [])),
    ).toEqual({
      decisions: ['fork_cow_snapshots'],
      tradeoffs: [],
      assumptions: ['cow_memory_headroom', 'os_cow_fork'],
      changes: ['change.split_io'],
    });
  });

  it('leaves out decisions the page already shows', () => {
    const parts = historyParts(report('self/history/component.ael_engine.json'), [
      'decision.six_crate_workspace',
    ]);
    expect(ids(parts).decisions).toEqual([
      'cli_first_without_mcp',
      'dir_fd_spec_containment',
      'in_memory_btreemap_graph',
      'sync_engine_async_cli_boundary',
    ]);
    expect(ids(parts).tradeoffs).toEqual(['in_memory_rebuild_vs_incremental_cache']);
  });

  it("leaves out a tradeoff page's own tradeoff, drawn by its section", () => {
    const own = 'tradeoff.in_memory_rebuild_vs_incremental_cache';
    expect(ids(historyParts(report(`self/history/${own}.json`), [own])).tradeoffs).toEqual([]);
  });
});
