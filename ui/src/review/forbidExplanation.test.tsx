import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { EditContractBatch } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { FieldValue } from '../document/FieldValue';
import { textOf } from '../testing/markup';
import { EditContractView } from './EditContractView';

it('shows `per` and `reason` on declared and effective boundaries', () => {
  const graph = buildGraph({ view: 'query', query: '', matches: [] });
  const render = (children: ReturnType<typeof createElement>) =>
    renderToStaticMarkup(
      createElement(WorkspaceScope, { ws: 'self', graph, links: 'inert', children }),
    );
  const forbid = {
    kind: 'component' as const,
    id: 'target',
    per: { kind: 'decision' as const, id: 'log_first' },
    reason: 'Rank',
  };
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
              per: 'decision.log_first',
            },
          ],
        },
      },
    ],
  };
  for (const view of [
    createElement(FieldValue, { field: 'forbids', value: [forbid] }),
    createElement(EditContractView, { batch }),
  ]) {
    const text = textOf(render(view));
    expect(text).toContain('component.target');
    expect(text).toContain('decision.log_first');
    expect(text).toContain(forbid.reason);
  }
});
