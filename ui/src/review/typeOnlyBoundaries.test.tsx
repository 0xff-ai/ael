import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { EditContractBatch } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { FieldValue } from '../document/FieldValue';
import { EditContractView } from './EditContractView';

it('shows the exemption on declared and effective Workbench boundaries', () => {
  const graph = buildGraph({ view: 'query', query: '', matches: [] });
  const render = (children: ReturnType<typeof createElement>) =>
    renderToStaticMarkup(
      createElement(WorkspaceScope, { ws: 'self', graph, links: 'inert', children }),
    );
  const target = { kind: 'component' as const, id: 'target' };
  const option = { ...target, reason: 'Rank', allow_explicit_type_only_imports: true };
  expect(render(createElement(FieldValue, { field: 'forbids', value: [option] }))).toContain(
    'Allows explicit type-only imports/exports.',
  );
  const batch: EditContractBatch = {
    corpus_status: 'complete',
    items: [
      {
        status: 'ok',
        file: 'app.ts',
        contract: {
          canonical: 'app.ts',
          kind: 'source',
          ownership: 'owned',
          exists: true,
          boundaries_enforced: true,
          owners: [],
          forbids: [
            {
              target: 'component.target',
              declared_by: 'component.parent',
              reason: 'Rank',
              per: null,
              allow_explicit_type_only_imports: true,
            },
          ],
        },
      },
    ],
  };
  expect(render(createElement(EditContractView, { batch }))).toContain(
    'Allows explicit type-only imports/exports.',
  );
});
