import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { ShowEntityDetail } from '../ael/schema';
import { renderInWorkspace } from '../testing/render';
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

// The card reads the verifiers' files from the server. These tests cover what it shows without them.
beforeEach(() => {
  vi.stubGlobal('fetch', () => new Promise(() => {}));
});
afterEach(() => {
  vi.unstubAllGlobals();
});

it('shows declared gaps beside the verifiers', async () => {
  const card = await renderInWorkspace(<GroundingCard detail={detail} pinned={false} />);
  await expect.element(card).toMatchTextContent('spec_changes_need_acceptance');
  await expect.element(card.getByRole('heading', { name: gapsHeading(true, true) })).toBeVisible();
  await expect
    .element(card.getByRole('listitem'))
    .toHaveTextContent('Branch move between protection and drift stages');
});

it('does not call an entity without verifiers partly verified', async () => {
  const unverified = { ...detail, impl_binding: { gaps: [{ reason: 'No automated proof yet' }] } };
  const card = await renderInWorkspace(<GroundingCard detail={unverified} pinned={false} />);
  await expect
    .element(card.getByRole('heading', { name: gapsHeading(false, true), exact: true }))
    .toBeVisible();
  await expect.element(card.getByRole('listitem')).toHaveTextContent('No automated proof yet');
  await expect.element(card).not.toMatchTextContent('spec_changes_need_acceptance');
});

it('marks only forbids edges as forbidden and excludes forbids_per decisions from forbidden dependencies', async () => {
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
  /** The entities a card links to, and whether it marks any of them as forbidden. */
  const linksOf = async (entityDetail: ShowEntityDetail) => {
    const view = await renderInWorkspace(<GroundingCard detail={entityDetail} pinned={false} />, {
      graph: fullGraph,
    });
    const refs = [...view.element().querySelectorAll<HTMLElement>('[data-ref]')];
    return {
      refs: refs.map((ref) => ref.dataset.ref),
      forbidden: view.element().querySelector('[data-forbid]') !== null,
    };
  };

  expect(await linksOf(vdbe)).toEqual({ refs: ['component.wal'], forbidden: true });
  expect(await linksOf(wal)).toEqual({ refs: ['component.vdbe'], forbidden: true });
  expect(await linksOf(rationale)).toEqual({ refs: ['component.vdbe'], forbidden: false });
});
