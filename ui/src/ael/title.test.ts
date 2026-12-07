import { expect, it } from 'vitest';
import { titleOf } from './title';

it.each(['AEL Model', 'B-Tree', 'etcd', 'journal_mode'])(
  'preserves the authored title %s',
  (title) => {
    expect(titleOf({ title })).toEqual({ text: title, mono: false });
  },
);
