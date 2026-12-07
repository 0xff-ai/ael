import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { EditContract, EditContractBatch, LockState } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { fixtureGraph } from '../testing/live';
import { EditContractView } from './EditContractView';

const lockStates: LockState[] = ['match', 'signature_changed', 'unlocked'];

it('renders ownership, live operation contracts and verifiers', () => {
  const batch: EditContractBatch = {
    corpus_status: 'complete',
    items: [
      {
        status: 'ok',
        file: 'crates/ael-engine/src/session/mod.rs',
        contract: {
          kind: 'source',
          exists: true,
          boundaries_enforced: true,
          owners: [{ entity: 'component.ael_engine', glob: 'crates/ael-engine/**', primary: true }],
          decisions: [{ entity: 'decision.session_role', via: 'component.ael_engine' }],
          forbids: [
            {
              declared_by: 'component.ael_engine',
              target: 'component.ael_cli',
              reason: 'Surfaces depend on the engine.',
              per: ['imports'],
            },
          ],
          anchors: lockStates.map((lock_state, index) => ({
            lock_state,
            entities: ['operation.ael_engine::run_check'],
            lines: [20 + index, 42 + index],
            operation: {
              title: 'Run check',
              statement: 'Check the worktree.',
              pre: ['The repository is loaded.'],
              post: ['Return diagnostics.'],
              errors: { invalid_root: 'No repository.' },
              extra: { executor: 'io_threads', flags: ['async', 'buffered'] },
            },
            signature: `pub fn check_${index}() -> Report`,
            symbol: `session::check_${index}`,
          })),
          verifiers: [
            {
              entity: 'operation.ael_engine::run_check',
              kind: 'symbol',
              target: 'verifies_rules',
              file: 'src/tests.rs',
              line: 12,
            },
          ],
          tests: ['src/session/tests.rs'],
        },
      },
    ],
  };
  const html = renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: fixtureGraph('self'),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React’s createElement types require this prop here.
      children: createElement(EditContractView, { batch }),
    }),
  );
  const rendered = html.replaceAll(/<[^>]+>/g, '');
  for (const value of [
    'crates/ael-engine/**',
    'decision.session_role',
    'Surfaces depend on the engine.',
    'signature differs from the lock',
    'not in the lock yet',
    'pub fn check_0() -&gt; Report',
    'session::check_0',
    'The repository is loaded.',
    'Return diagnostics.',
    'invalid_root',
    'No repository.',
    'executor',
    '&quot;io_threads&quot;',
    '[&quot;async&quot;,&quot;buffered&quot;]',
    'verifies_rules',
    'src/tests.rs:12',
    'src/session/tests.rs',
  ]) {
    expect(rendered).toContain(value);
  }
  expect(html).toContain('<wbr');
  expect(rendered).not.toContain('\u00b7');
});

/** One file's batch with `patch` over an ordinary, existing, enforced source contract. */
const single = (patch: Partial<EditContract> = {}): EditContractBatch => ({
  corpus_status: 'complete',
  items: [
    {
      status: 'ok',
      file: 'crates/ael-engine/src/lib.rs',
      contract: {
        kind: 'source',
        exists: true,
        boundaries_enforced: true,
        owners: [{ entity: 'component.ael_engine', glob: 'crates/ael-engine/**', primary: true }],
        ...patch,
      },
    },
  ],
});

const render = (batch: EditContractBatch) =>
  renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: fixtureGraph('self'),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React’s createElement types require this prop here.
      children: createElement(EditContractView, { batch }),
    }),
  ).replaceAll(/<[^>]+>/g, '');

it('stamps nothing for an ordinary file, and does not repeat a single file’s path', () => {
  const rendered = render(single());
  expect(rendered).not.toContain('Edit contract');
  expect(rendered).not.toContain('crates/ael-engine/src/lib.rs');
  expect(rendered).not.toMatch(/source|enforced|match/i);
});

it('stamps a prospective file and unenforced boundaries', () => {
  const rendered = render(single({ exists: false, boundaries_enforced: false }));
  expect(rendered).toContain('Prospective');
  expect(rendered).toContain('Unenforced boundaries');
});

it('stamps an anchor only when its lock state departs from a match', () => {
  const anchor = (lock_state: LockState, symbol: string) => ({
    lock_state,
    entities: ['operation.ael_engine::run_check'],
    lines: [1, 2],
    operation: null,
    signature: null,
    symbol,
  });
  const rendered = render(
    single({ anchors: [anchor('match', 'lib::a'), anchor('unlocked', 'lib::b')] }),
  );
  expect(rendered).toContain('not in the lock yet');
  expect(rendered).not.toContain('signature locked');
});

it('names an incomplete symbol index in the reader’s words', () => {
  const rendered = render({ ...single(), corpus_status: 'partial' });
  expect(rendered).toContain('incomplete symbol index');
  expect(rendered).not.toContain('corpus');
});

it('names each owner of decisions and forbids once', () => {
  const html = renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: fixtureGraph('self'),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React’s createElement types require this prop here.
      children: createElement(EditContractView, {
        batch: single({
          decisions: [
            { entity: 'decision.session_role', via: 'component.ael_engine' },
            { entity: 'decision.pure_model', via: 'component.ael_engine' },
          ],
          forbids: [
            {
              declared_by: 'component.ael_engine',
              target: 'component.ael_cli',
              per: [],
              reason: null,
            },
            {
              declared_by: 'component.ael_engine',
              target: 'component.ael_ast',
              per: [],
              reason: null,
            },
          ],
        }),
      }),
    }),
  );
  const rendered = html.replaceAll(/<[^>]+>/g, '');
  expect(rendered).not.toMatch(/Via|Declared by/);
  // Once as the leaf owner, once over the decisions, once over the forbids.
  expect(html.match(/data-ref="component\.ael_engine"/g)).toHaveLength(3);
});
