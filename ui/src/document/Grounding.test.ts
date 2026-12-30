import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { ShowEntityDetail } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { attributeValues, textOf } from '../testing/markup';
import { GroundingCard } from './Grounding';
import { gapsHeading } from './Margin';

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
    verifiers: [{ kind: 'symbol', name: 'spec_changes_need_acceptance' }],
    gaps: [{ reason: 'Branch move between protection and drift stages' }],
  },
};

const graph = buildGraph({
  view: 'query',
  query: 'all',
  matches: [detail],
});

const renderCard = (entityDetail: ShowEntityDetail) =>
  textOf(
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: new QueryClient() },
        createElement(WorkspaceScope, {
          ws: 'self',
          graph,
          links: 'inert',
          // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
          children: createElement(GroundingCard, { detail: entityDetail, pinned: false }),
        }),
      ),
    ),
  );

it('renders declared unverified gaps alongside verifiers on entity grounding', () => {
  const partial = gapsHeading(true, true);
  const rendered = renderCard(detail);
  expect(rendered).toContain('spec_changes_need_acceptance');
  expect(rendered).toContain(partial);
  expect(rendered).toContain('Branch move between protection and drift stages');

  const gapOnly = renderCard({
    ...detail,
    impl_binding: { gaps: [{ reason: 'No automated proof yet' }] },
  });
  expect(gapOnly).not.toContain('spec_changes_need_acceptance');
  // Without a verifier nothing is partly verified, and the heading must not say so.
  expect(gapOnly).toContain(gapsHeading(false, true));
  expect(gapOnly).not.toContain(partial);
  expect(gapOnly).toContain('No automated proof yet');
});

it('marks only forbids edges as forbidden and excludes forbids_per decisions from forbidden dependencies', () => {
  const vdbe: ShowEntityDetail = {
    entity: {
      key: { kind: 'component', id: 'vdbe' },
      title: 'VDBE',
      statement: 'Bytecode interpreter.',
      body: { Component: { external: false } },
    },
    outgoing: [
      {
        src: { kind: 'component', id: 'vdbe' },
        dst: { kind: 'component', id: 'wal' },
        rel: 'forbids',
      },
      {
        src: { kind: 'component', id: 'vdbe' },
        dst: { kind: 'decision', id: 'no_direct_wal' },
        rel: 'forbids_per',
      },
    ],
  };
  const wal: ShowEntityDetail = {
    entity: {
      key: { kind: 'component', id: 'wal' },
      title: 'WAL',
      statement: 'Write-ahead log.',
      body: { Component: { external: false } },
    },
    incoming: [
      {
        src: { kind: 'component', id: 'vdbe' },
        dst: { kind: 'component', id: 'wal' },
        rel: 'forbids',
      },
    ],
  };
  const rationale: ShowEntityDetail = {
    entity: {
      key: { kind: 'decision', id: 'no_direct_wal' },
      title: 'No direct WAL',
      statement: 'Keep page writes routed through pager.',
      body: { Decision: {} },
    },
    incoming: [
      {
        src: { kind: 'component', id: 'vdbe' },
        dst: { kind: 'decision', id: 'no_direct_wal' },
        rel: 'forbids_per',
      },
    ],
  };
  const fullGraph = buildGraph({
    view: 'query',
    query: 'all',
    matches: [vdbe, wal, rationale],
  });
  const renderHtml = (entityDetail: ShowEntityDetail) =>
    renderToStaticMarkup(
      createElement(WorkspaceScope, {
        ws: 'self',
        graph: fullGraph,
        links: 'inert',
        // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
        children: createElement(GroundingCard, { detail: entityDetail, pinned: false }),
      }),
    );

  const refs = (html: string) => attributeValues(html, 'data-ref');
  const marked = (html: string) => attributeValues(html, 'data-forbid').length > 0;

  const vdbeHtml = renderHtml(vdbe);
  expect(refs(vdbeHtml)).toEqual(['component.wal']);
  expect(marked(vdbeHtml)).toBe(true);

  const walHtml = renderHtml(wal);
  expect(refs(walHtml)).toEqual(['component.vdbe']);
  expect(marked(walHtml)).toBe(true);

  const rationaleHtml = renderHtml(rationale);
  expect(refs(rationaleHtml)).toEqual(['component.vdbe']);
  expect(marked(rationaleHtml)).toBe(false);
});
