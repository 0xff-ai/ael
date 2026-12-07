import type { CoverageSummary } from '../ael/schema';

interface Meter {
  text: string;
  /** Filled share of the bar in [0, 1]; absent when there is nothing to measure against. */
  fraction?: number;
}

const n = (x: number) => x.toLocaleString('en-US');

/** A spec-only workspace indexes no source: 0 / 0 has no bar. */
export function coverageMeter(c: CoverageSummary): Meter {
  const total = c.total_public_symbols;
  return {
    text: `${n(c.modeled_public_symbols)} / ${n(total)}`,
    fraction: total === 0 ? undefined : c.modeled_public_symbols / total,
  };
}
