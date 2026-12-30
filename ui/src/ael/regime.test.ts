import { expect, it } from 'vitest';
import { regimeText } from './regime';
import type { Regime } from './schema';

it.each<Regime>([
  { journal_mode: ['WAL'], synchronous: ['EXTRA', 'FULL'] },
  { journal_mode: ['DELETE', 'PERSIST', 'TRUNCATE'] },
])('keeps every field and value of %j in plain text', (regime) => {
  const terms = Object.entries(regime).flatMap(([field, values]) => [field, ...values]);
  const text = regimeText(regime);
  expect(terms.filter((term) => !text.includes(term))).toEqual([]);
});
