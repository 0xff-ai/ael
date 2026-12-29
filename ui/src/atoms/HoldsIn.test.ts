import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { regimeText } from '../ael/regime';
import type { Regime } from '../ael/schema';
import { HoldsIn } from './HoldsIn';

const wal: Regime = { journal_mode: ['WAL'], synchronous: ['EXTRA', 'FULL'] };
const rollback: Regime = { journal_mode: ['DELETE', 'PERSIST', 'TRUNCATE'] };

/** The text a reader sees, a line per regime. */
const lines = (regimes: readonly Regime[]): string[] =>
  renderToStaticMarkup(createElement(HoldsIn, { regimes }))
    .split('<span class="t-body')
    .slice(1)
    .map((line) => line.replace(/^[^>]*>/, '').replace(/<[^>]+>/g, ''));

describe('HoldsIn', () => {
  it('joins fields with "and" and values with "or"', () => {
    expect(lines([wal])).toEqual([
      'Holds only when journal_mode is WAL and synchronous is EXTRA or FULL',
    ]);
  });

  it('gives each alternative its own line', () => {
    expect(lines([rollback, wal])).toEqual([
      'Holds only when journal_mode is DELETE, PERSIST or TRUNCATE',
      'or when journal_mode is WAL and synchronous is EXTRA or FULL',
    ]);
  });

  it('reads the same as plain text', () => {
    expect(regimeText(rollback)).toBe('journal_mode is DELETE, PERSIST or TRUNCATE');
    expect(regimeText(wal)).toBe('journal_mode is WAL and synchronous is EXTRA or FULL');
  });
});
