import { expect, it } from 'vitest';
import type { ShowEntityDetail } from '../ael/schema';
import { renderInWorkspace } from '../testing/render';
import { EntryBody } from './EntryBody';

const STATEMENT = 'Keep page writes routed through pager.';
const RATIONALE = 'Writes keep their order.';
const decision: ShowEntityDetail = {
  entity: {
    key: { kind: 'decision', id: 'no_direct_wal' },
    title: 'No direct WAL',
    statement: STATEMENT,
    rationale: RATIONALE,
    body: { Decision: { rejected_alternatives: { direct: 'Loses the order.' } } },
  },
};
const invariant: ShowEntityDetail = {
  entity: {
    ...decision.entity,
    key: { kind: 'invariant', id: 'write_order' },
    body: { Invariant: { category: 'consistency' } },
  },
};

it.each([
  ['a decision with its rationale', decision, ['rationale']],
  ['any other entity by its statement', invariant, []],
])('writes %s', async (_, detail, fields) => {
  const entry = await renderInWorkspace(<EntryBody detail={detail} />);
  await expect.element(entry).toMatchTextContent(STATEMENT);
  const rows = [...entry.element().querySelectorAll<HTMLElement>('[data-field]')];
  expect(rows.map((row) => row.dataset.field)).toEqual(fields);
});
