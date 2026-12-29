import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type {
  GoverningDecision,
  HistoryAssumption,
  HistoryChange,
  HistoryReport,
  ParsedTradeoff,
} from '../ael/schema';

interface HistoryParts {
  decisions: GoverningDecision[];
  tradeoffs: ParsedTradeoff[];
  assumptions: HistoryAssumption[];
  changes: HistoryChange[];
}

/**
 * The parts of a history report a panel shows, without the entities the page already presents in
 * full (`shown`, canonical keys): assumptions in the sheet, a tradeoff page's own beam.
 */
export function historyParts(history: HistoryReport, shown: readonly string[]): HistoryParts {
  const fresh = <T extends { key: EntityKey }>(items: readonly T[] = []) =>
    items.filter((i) => !shown.includes(keyOf(i.key)));
  return {
    decisions: fresh(history.governing_decisions),
    tradeoffs: fresh(history.tradeoffs),
    assumptions: fresh(history.assumptions),
    changes: history.active_changes ?? [],
  };
}
