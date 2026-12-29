// `holds_in` in words: the regimes in which a guarantee holds.
import type { Regime } from './schema';

/** "a", "a or b", "a, b or c". */
const either = (values: readonly string[]): string =>
  values.length < 2
    ? values.join('')
    : `${values.slice(0, -1).join(', ')} or ${values[values.length - 1]}`;

/** One regime as plain text: "journal_mode is WAL and synchronous is EXTRA or FULL". */
export const regimeText = (regime: Regime): string =>
  Object.entries(regime)
    .map(([field, values]) => `${field} is ${either(values)}`)
    .join(' and ');
