import { expect, it } from 'vitest';
import type { Regime } from '../ael/schema';
import { renderInWorkspace } from '../testing/render';
import { HoldsIn } from './HoldsIn';

const wal: Regime = { journal_mode: ['WAL'], synchronous: ['EXTRA', 'FULL'] };
const rollback: Regime = { journal_mode: ['DELETE', 'PERSIST', 'TRUNCATE'] };

/** Every field and value a regime names. */
const termsOf = (regime: Regime): string[] =>
  Object.entries(regime).flatMap(([field, values]) => [field, ...values]);

it('gives each regime its own line, holding all of its fields and values and no other', async () => {
  const view = await renderInWorkspace(<HoldsIn regimes={[rollback, wal]} />);
  const lines = [...view.element().querySelectorAll('[data-regime]')];
  const known = [...new Set([...termsOf(rollback), ...termsOf(wal)])];
  const shown = lines.map((line) => known.filter((term) => line.textContent.includes(term)));
  expect(shown).toEqual([termsOf(rollback), termsOf(wal)]);
});

it.each([[undefined], [[]]])(
  'renders nothing for a guarantee that always holds (%j)',
  async (none) => {
    const view = await renderInWorkspace(<HoldsIn regimes={none} />);
    expect(view.element()).toBeEmptyDOMElement();
  },
);
