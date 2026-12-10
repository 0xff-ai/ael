// A diff mark and its letter, apart from `marks.tsx` so the atlas can draw them without the queries.
export type DiffMark = 'added' | 'amended' | 'renamed' | 'removed';

/** A diff mark as the one letter a row or card shows. */
export const DIFF_LETTER: Record<DiffMark, string> = {
  added: 'A',
  amended: 'M',
  renamed: 'R',
  removed: 'D',
};
