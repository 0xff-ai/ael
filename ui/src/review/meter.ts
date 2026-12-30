import type { CoverageSummary } from '../ael/schema';

interface Meter {
  text: string;
  /** Filled share of the bar in [0, 1]; absent when there is nothing to measure against. */
  fraction?: number;
}

const formatCount = (count: number) => count.toLocaleString('en-US');

/** A spec-only workspace indexes no source: 0 / 0 has no bar. */
export function coverageMeter(coverage: CoverageSummary): Meter {
  const total = coverage.total_public_symbols;
  return {
    text: `${formatCount(coverage.modeled_public_symbols)} / ${formatCount(total)}`,
    fraction: total === 0 ? undefined : coverage.modeled_public_symbols / total,
  };
}
