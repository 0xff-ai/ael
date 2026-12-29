import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { EditContract } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { EditContractView } from './EditContractView';

const contract: EditContract = {
  canonical: 'app.ts',
  kind: 'source',
  ownership: 'owned',
  exists: true,
  boundaries_enforced: true,
  owners: [],
};

const render = (over: Partial<EditContract>) =>
  renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: buildGraph({ view: 'query', query: '', matches: [] }),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
      children: createElement(EditContractView, {
        batch: {
          corpus_status: 'complete',
          items: [{ status: 'ok', file: 'app.ts', contract: { ...contract, ...over } }],
        },
      }),
    }),
  );

it('tells an ordinary file, one not written yet and one outside enforcement apart', () => {
  const views = [{}, { exists: false }, { boundaries_enforced: false }].map(render);
  expect(new Set(views).size).toBe(views.length);
});
