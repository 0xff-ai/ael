import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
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
    verifiers: [{ kind: 'symbol', name: 'spec_changes_need_acceptance' }],
    gaps: [{ reason: 'Branch move between protection and drift stages' }],
  },
};

const graph = buildGraph({
  view: 'query',
  query: 'all',
  matches: [detail],
});

const renderCard = (d: ShowEntityDetail) =>
  renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client: new QueryClient() },
      createElement(WorkspaceScope, {
        ws: 'self',
        graph,
        links: 'inert',
        // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
        children: createElement(GroundingCard, { detail: d, pinned: false }),
      }),
    ),
  ).replaceAll(/<[^>]+>/g, ' ');

it('renders declared unverified gaps alongside verifiers on entity grounding', () => {
  const rendered = renderCard(detail);
  expect(rendered).toContain('Verified by');
  expect(rendered).toContain('Unverified gaps (partial)');
  expect(rendered).toContain('Branch move between protection and drift stages');

  const gapOnly = renderCard({
    ...detail,
    impl_binding: { gaps: [{ reason: 'No automated proof yet' }] },
  });
  expect(gapOnly).toContain('Unverified gaps');
  expect(gapOnly).not.toContain('Unverified gaps (partial)');
  expect(gapOnly).toContain('No automated proof yet');
});

it('applies forbid styling only to forbids edges and excludes forbids_per decisions from forbidden dependencies', () => {
  const vdbe: ShowEntityDetail = {
    entity: {
      key: { kind: 'component', id: 'vdbe' },
      title: 'VDBE',
      statement: 'Bytecode interpreter.',
      body: { Component: { external: false, visibility: 'public' } },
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
      body: { Component: { external: false, visibility: 'public' } },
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
  const renderHtml = (d: ShowEntityDetail) =>
    renderToStaticMarkup(
      createElement(WorkspaceScope, {
        ws: 'self',
        graph: fullGraph,
        links: 'inert',
        // biome-ignore lint/correctness/noChildrenProp: React's createElement types require this prop here.
        children: createElement(GroundingCard, { detail: d, pinned: false }),
      }),
    );

  const vdbeHtml = renderHtml(vdbe);
  expect(vdbeHtml).toContain('Forbidden dependencies');
  expect(vdbeHtml).toContain('WAL');
  expect(vdbeHtml).not.toContain('No direct WAL');

  const walHtml = renderHtml(wal);
  expect(walHtml).toContain('forbidden to');
  expect(walHtml).toContain('data-forbid');

  const rationaleHtml = renderHtml(rationale);
  expect(rationaleHtml).toContain('forbid basis for');
  expect(rationaleHtml).not.toContain('data-forbid');
});
