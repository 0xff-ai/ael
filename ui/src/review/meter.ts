import type { CoverageSummary } from '../ael/schema';

interface Meter {
  text: string;
  /** Filled share of the bar in [0, 1]; absent when there is nothing to measure against. */
  fraction?: number;
}

interface CoverageMeters {
  files: Meter;
  symbols: Meter;
}

const n = (x: number) => x.toLocaleString('en-US');

function ratio(count: number, total: number): Meter {
  return {
    text: `${n(count)} / ${n(total)}`,
    fraction: total === 0 ? undefined : count / total,
  };
}

/**
 * File-ownership and explicit public-symbol anchoring ratios.
 * A spec-only workspace indexes no source: both fractions are absent.
 */
export function coverageMeters(c: CoverageSummary): CoverageMeters {
  return {
    files: ratio(c.owned_files, c.total_files),
    symbols: ratio(c.anchored_public_symbols, c.total_public_symbols),
  };
}
