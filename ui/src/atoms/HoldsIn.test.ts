import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { regimeText } from '../ael/regime';
import type { Regime } from '../ael/schema';
import { textOf } from '../testing/markup';
import { HoldsIn } from './HoldsIn';

const wal: Regime = { journal_mode: ['WAL'], synchronous: ['EXTRA', 'FULL'] };
const rollback: Regime = { journal_mode: ['DELETE', 'PERSIST', 'TRUNCATE'] };

/** Every field and value a regime names. */
const terms = (regime: Regime): string[] =>
  Object.entries(regime).flatMap(([field, values]) => [field, ...values]);

/** The text of each regime's line, in order. */
const lines = (regimes: readonly Regime[] | undefined): string[] =>
  renderToStaticMarkup(createElement(HoldsIn, { regimes }))
    .split(' data-regime=')
    .slice(1)
    .map((line) => textOf(`<span${line}`));

describe('HoldsIn', () => {
  it('gives each regime its own line, holding all of its fields and values and no other', () => {
    const [first, second, ...rest] = lines([rollback, wal]);
    expect(rest).toEqual([]);
    for (const term of terms(rollback)) {
      expect(first).toContain(term);
    }
    for (const term of terms(wal)) {
      expect(second).toContain(term);
    }
    for (const value of ['WAL', 'synchronous']) {
      expect(first).not.toContain(value);
    }
    for (const value of rollback.journal_mode ?? []) {
      expect(second).not.toContain(value);
    }
  });

  it.each([[undefined], [[]]])('renders nothing for a guarantee that always holds (%j)', (none) => {
    expect(renderToStaticMarkup(createElement(HoldsIn, { regimes: none }))).toBe('');
  });

  it('keeps every field and value in plain text', () => {
    for (const regime of [wal, rollback]) {
      for (const term of terms(regime)) {
        expect(regimeText(regime)).toContain(term);
      }
    }
  });
});
