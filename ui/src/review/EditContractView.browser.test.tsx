import { expect, it } from 'vitest';
import type { EditContract, EditContractBatch } from '../ael/schema';
import { FieldValue } from '../document/FieldValue';
import { renderInWorkspace } from '../testing/render';
import { EditContractView } from './EditContractView';

const contract: EditContract = {
  canonical: 'app.ts',
  kind: 'source',
  ownership: 'owned',
  exists: true,
  boundaries_enforced: true,
  owners: [],
};

const batchOf = (over: Partial<EditContract>): EditContractBatch => ({
  corpus_status: 'complete',
  items: [{ status: 'ok', file: 'app.ts', contract: { ...contract, ...over } }],
});

it('tells an ordinary file, one not written yet and one outside enforcement apart', async () => {
  const texts = new Set<string>();
  for (const over of [{}, { exists: false }, { boundaries_enforced: false }]) {
    const view = await renderInWorkspace(<EditContractView batch={batchOf(over)} />);
    texts.add(view.element().textContent);
  }
  expect(texts.size).toBe(3);
});

it('announces why a file has no contract', async () => {
  const error = { code: 'invalid_path', message: 'app.ts is outside the workspace' } as const;
  const batch: EditContractBatch = {
    corpus_status: 'complete',
    items: [{ status: 'error', file: 'app.ts', error }],
  };
  const view = await renderInWorkspace(<EditContractView batch={batch} />);
  await expect.element(view.getByRole('alert')).toHaveTextContent(error.message);
});

it.each([
  [
    'a declared',
    <FieldValue
      key="declared"
      field="forbids"
      value={[
        {
          kind: 'component',
          id: 'target',
          per: { kind: 'decision', id: 'log_first' },
          reason: 'Rank',
        },
      ]}
    />,
  ],
  [
    'an effective',
    <EditContractView
      key="effective"
      batch={batchOf({
        forbids: [
          {
            target: 'component.target',
            declared_by: 'component.parent',
            reason: 'Rank',
            per: 'decision.log_first',
          },
        ],
      })}
    />,
  ],
])('shows the target, decision and reason of %s boundary', async (_, boundary) => {
  const view = await renderInWorkspace(boundary);
  await expect.element(view).toMatchTextContent('component.target');
  await expect.element(view).toMatchTextContent('decision.log_first');
  await expect.element(view).toMatchTextContent('Rank');
});
