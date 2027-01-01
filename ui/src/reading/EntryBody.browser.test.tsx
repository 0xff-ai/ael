import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Locator } from 'vitest/browser';
import { buildGraph } from '../ael/graph';
import type { ShowEntityDetail } from '../ael/schema';
import { renderInWorkspace } from '../testing/render';
import { EntryBody } from './EntryBody';
import { fieldsOf } from './passage';

const STATEMENT = 'Unaccepted spec changes block checks.';
const GAP = 'Branch move between protection and drift stages';
const detail: ShowEntityDetail = {
  entity: {
    key: { kind: 'invariant', id: 'protected_spec' },
    title: 'Protected spec',
    statement: STATEMENT,
    rationale: 'A review can rely on what it accepted.',
    body: {
      Invariant: {
        category: 'security',
        scope: [{ kind: 'component', id: 'ael_engine' }],
      },
    },
  },
  impl_binding: {
    verifiers: [{ kind: 'symbol', name: 'spec_changes_need_acceptance' }],
    gaps: [{ reason: GAP }],
  },
};

// The verifiers' files come from the server. These tests cover what the entry shows without them.
beforeEach(() => {
  vi.stubGlobal('fetch', () => new Promise(() => {}));
});
afterEach(() => {
  vi.unstubAllGlobals();
});

/** An entity with every field it has. */
const Whole = ({ of }: { of: ShowEntityDetail }) => <EntryBody detail={of} fields={fieldsOf(of)} />;

/** The fields an entry shows, in its order. */
const fieldsIn = (entry: Locator) =>
  [...entry.element().querySelectorAll<HTMLElement>('[data-field]')].map(
    (row) => row.dataset.field,
  );

it('writes the statement, then every field it is given', async () => {
  const entry = await renderInWorkspace(<Whole of={detail} />);
  await expect.element(entry).toMatchTextContent(STATEMENT);
  await expect.element(entry).toMatchTextContent('spec_changes_need_acceptance');
  await expect.element(entry).toMatchTextContent(GAP);
  expect(fieldsIn(entry)).toEqual([
    'rationale',
    'body.category',
    'body.scope',
    'verifiers',
    'gaps',
  ]);
});

it('has no verifiers for an entity that only declares a gap', async () => {
  const unverified = { ...detail, impl_binding: { gaps: [{ reason: 'No automated proof yet' }] } };
  const entry = await renderInWorkspace(<Whole of={unverified} />);
  await expect.element(entry).toMatchTextContent('No automated proof yet');
  expect(fieldsIn(entry)).toEqual(['rationale', 'body.category', 'body.scope', 'gaps']);
});

it('marks a forbidden dependency from both ends, and never the decision that forbids it', async () => {
  const vdbe: ShowEntityDetail = {
    entity: {
      key: { kind: 'component', id: 'vdbe' },
      title: 'VDBE',
      statement: 'Bytecode interpreter.',
      body: {
        Component: {
          external: false,
          forbids: [
            {
              kind: 'component',
              id: 'wal',
              reason: 'Writes keep their order.',
              per: { kind: 'decision', id: 'no_direct_wal' },
            },
          ],
        },
      },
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
  /** The entities an entry links to, and the rows it marks as forbidden. */
  const linksOf = async (entityDetail: ShowEntityDetail) => {
    const view = await renderInWorkspace(<Whole of={entityDetail} />, {
      graph: fullGraph,
    });
    const refs = [...view.element().querySelectorAll<HTMLElement>('[data-ref]')];
    const marks = [...view.element().querySelectorAll('[data-forbid]')];
    return {
      refs: refs.map((ref) => ref.dataset.ref),
      forbidden: marks.map((mark) => mark.closest<HTMLElement>('[data-field]')?.dataset.field),
    };
  };

  expect(await linksOf(vdbe)).toEqual({
    refs: ['component.wal', 'decision.no_direct_wal'],
    forbidden: ['body.forbids'],
  });
  expect(await linksOf(wal)).toEqual({ refs: ['component.vdbe'], forbidden: ['in.forbids'] });
  expect(await linksOf(rationale)).toEqual({ refs: ['component.vdbe'], forbidden: [] });
});
