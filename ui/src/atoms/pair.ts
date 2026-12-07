// A label/value pair as every table in the app sets it: label above value in a container
// narrower than 480 (a phone, the margin), the label in a 96 lane from there. The
// list holding the pairs is the `@container` (`PAIRS`), so the query follows the column the
// table sits in rather than the viewport.

/** The list of pairs: the container the pairs query. */
export const PAIRS = '@container';

/** One pair: stacked, then side by side from 480. */
export const PAIR = 'flex flex-col @min-[480px]:flex-row @min-[480px]:items-start';

/** The label: on its own line, then in the 96 lane. */
export const PAIR_LABEL = '@min-[480px]:w-24 @min-[480px]:shrink-0';
