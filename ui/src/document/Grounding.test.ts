import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { ShowEntityDetail } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { GroundingCard } from './Grounding';

const detail: ShowEntityDetail = {
  entity: {
    key: { kind: 'invariant', id: 'protected_spec' },
    title: 'Protected spec',
    statement: 'Unaccepted spec changes block checks.',
    body: {
      Invariant: {
        category: 'security',
        scope: [{ kind: 'component', id: 'ael_engine' }],
      },
    },
  },
  impl_binding: {
    verified_by: [{ kind: 'symbol', name: 'spec_changes_need_acceptance', file: 'tests/sec.rs' }],
    unverified: [{ reason: 'Branch move between protection and drift stages' }],
  },
};

const graph = buildGraph({
  view: 'query',
  query: 'all',
  matches: [detail],
});

const renderCard = (d: ShowEntityDetail) =>
  renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph,
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
      children: createElement(GroundingCard, { detail: d, pinned: false }),
    }),
  ).replaceAll(/<[^>]+>/g, ' ');

it('renders declared unverified gaps alongside verifiers on entity grounding', () => {
  const rendered = renderCard(detail);
  expect(rendered).toContain('Verified by');
  expect(rendered).toContain('Unverified gaps (partial)');
  expect(rendered).toContain('Branch move between protection and drift stages');

  const gapOnly = renderCard({
    ...detail,
    impl_binding: { unverified: [{ reason: 'No automated proof yet' }] },
  });
  expect(gapOnly).toContain('Unverified gaps');
  expect(gapOnly).not.toContain('Unverified gaps (partial)');
  expect(gapOnly).toContain('No automated proof yet');
});
