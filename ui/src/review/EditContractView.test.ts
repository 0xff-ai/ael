import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { EditContract, EditContractBatch, PinState } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { fixtureGraph } from '../testing/live';
import { EditContractView } from './EditContractView';

const render = (batch: EditContractBatch) =>
  renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: fixtureGraph('self'),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React’s createElement types require this prop here.
      children: createElement(EditContractView, { batch }),
    }),
  );
const text = (batch: EditContractBatch) => render(batch).replaceAll(/<[^>]+>/g, '');

/** One file's batch with `patch` over an ordinary, existing, enforced source contract. */
const single = (patch: Partial<EditContract> = {}): EditContractBatch => ({
  corpus_status: 'complete',
  items: [
    {
      status: 'ok',
      file: 'crates/ael-engine/src/lib.rs',
      contract: {
        canonical: 'crates/ael-engine/src/lib.rs',
        kind: 'source',
        ownership: 'owned',
        exists: true,
        boundaries_enforced: true,
        owners: [{ entity: 'component.ael_engine', glob: 'crates/ael-engine/**', primary: true }],
        ...patch,
      },
    },
  ],
});

it('renders ownership, live operation contracts and verifiers', () => {
  const batch = single({
    decisions: [{ entity: 'decision.session_role', via: 'component.ael_engine' }],
    forbids: [
      {
        declared_by: 'component.ael_engine',
        target: 'component.ael_cli',
        reason: 'Surfaces depend on the engine.',
        per: ['imports'],
      },
    ],
    anchors: [
      {
        pin_state: 'signature_changed',
        entities: ['operation.ael_engine::run_check'],
        lines: [20, 42],
        signature: 'pub fn check_0() -> Report',
        symbol: 'session::check_0',
      },
    ],
    operations: {
      'operation.ael_engine::run_check': {
        title: 'Run check',
        statement: 'Check the worktree.',
        pre: ['The repository is loaded.'],
        post: ['Return diagnostics.'],
        errors: { invalid_root: 'No repository.' },
        extra: { executor: 'io_threads', flags: ['async', 'buffered'] },
      },
    },
    unverified_gaps: [
      { entity: 'operation.ael_engine::run_check', reason: 'Cold cache', partial: true },
    ],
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
  });
  const html = render(batch);
  const rendered = html.replaceAll(/<[^>]+>/g, '');
  for (const value of [
    'crates/ael-engine/**',
    'decision.session_role',
    'Surfaces depend on the engine.',
    'signature differs from the pinned version',
    'session::check_0',
    'The repository is loaded.',
    'Return diagnostics.',
    'invalid_root',
    'verifies_rules',
    'Partial coverage: Cold cache',
    'src/tests.rs:12',
    'src/session/tests.rs',
  ])
    expect(rendered).toContain(value);
  expect(html).toContain('<wbr');
  expect(rendered).not.toContain('\u00b7');
});

it('keeps related decisions and operations separate from local obligations', () => {
  const html = render(
    single({
      decisions: [{ entity: 'decision.receipt', via: 'invariant.durable' }],
      also_in_scope: {
        decisions: ['decision.memory_only'],
        operations: ['operation.queue::poll'],
      },
    }),
  );
  const related = html.match(/<details\b[^>]*>[\s\S]*?<\/details>/)?.[0];
  expect(related).toContain('Also in scope');
  expect(related).toContain('decision.memory_only');
  expect(related).toContain('operation.queue::poll');
  expect(related).not.toContain('decision.receipt');
  expect(related).not.toContain('Invariants');
  expect(text(single())).not.toContain('Also in scope');
});

it('shows each operation body once, including a second operation on the same symbol', () => {
  const enqueue = 'operation.queue::enqueue';
  const inspect = 'operation.queue::inspect';
  const operation = { title: 'Enqueue', statement: 'Queue a job.', pre: [], post: [], errors: {} };
  const shared = {
    pin_state: 'match' as const,
    entities: [enqueue, inspect],
    lines: [3, 10],
    signature: null,
    symbol: 'queue::route',
    purposes: {
      [enqueue]: ['Read the job.', 'Check the ticket.'],
      [inspect]: ['Read the ticket.'],
    },
  };
  const rendered = text(
    single({
      anchors: [
        shared,
        {
          ...shared,
          symbol: 'queue::store',
          lines: [12, 16],
          entities: [enqueue],
          purposes: { [enqueue]: ['Persist the job.', operation.statement] },
        },
      ],
      code_bindings: [{ entity: inspect, purpose: 'Look up a ticket.' }],
      operations: {
        [enqueue]: {
          ...operation,
          direct_effects: ['blocking', 'io'],
          satisfies: ['requirement.receipt'],
          description: 'Retries use the same ticket.',
          rationale: 'Replies can be lost.',
        },
        [inspect]: { ...operation, title: 'Inspect', statement: 'Look up a ticket.' },
      },
      forbidden_effects: [{ entity: 'flow.submit', title: 'Submit', effects: ['unsafe'] }],
    }),
  );
  for (const phrase of [
    'Queue a job.',
    'Look up a ticket.',
    'Read the job.',
    'Read the ticket.',
    'Check the ticket.',
    'Persist the job.',
    'Retries use the same ticket.',
    'Replies can be lost.',
    'requirement.receipt',
    'Direct effects',
    'blocking',
    'Forbidden effects',
    'flow.submit',
    'unsafe',
  ])
    expect(rendered.split(phrase)).toHaveLength(2);
});

it.each([true, false])(
  'keeps the conditions of each rule with operations present = %s',
  (withOperation) => {
    const gate = (value: string) => ({
      config: { kind: 'config' as const, id: 'tasks::mode' },
      any_of: [value],
    });
    const rendered = text(
      single({
        operations: withOperation
          ? {
              'operation.tasks::publish': {
                title: 'Publish',
                statement: 'Publish a job.',
                pre: [],
                post: [],
                errors: {},
                when: [gate('enabled')],
                preserves: ['invariant.durable'],
              },
            }
          : undefined,
        invariants: [
          {
            entity: 'invariant.durable',
            title: 'Durable',
            category: 'safety',
            scope: 'component',
            via: 'component.tasks',
            statement: 'Wait for sync.',
            description: 'A receipt alone never confirms a job.',
            when: [gate('synced')],
            assumes: ['assumption.storage'],
            bounds: [
              {
                owner: { kind: 'invariant', id: 'durable' },
                measure: { kind: 'measure', id: 'lag' },
                op: '<=',
                limit: 20,
                unit: 'ms',
                workload: 'single job',
              },
            ],
          },
        ],
        constraints: [
          {
            entity: 'constraint.offline',
            title: 'Local only',
            category: 'policy',
            scope: 'ancestor',
            via: 'component.storage',
            statement: 'Stay on this host.',
            rationale: 'The offline host cannot reach the broker.',
            when: [gate('disconnected')],
          },
        ],
        assumptions: [
          {
            key: { kind: 'assumption', id: 'storage' },
            title: 'Barrier',
            statement: 'The device honors a sync.',
            status: 'challenged',
            if_broken: 'Confirmed data can be lost.',
          },
        ],
        component_verifiers: [
          {
            entity: 'invariant.durable',
            kind: 'file',
            target: 'tests/restart.rs',
            file: 'tests/restart.rs',
            line: null,
            purpose: 'Check the queue after a restart.',
          },
        ],
      }),
    );
    for (const phrase of [
      'Wait for sync.',
      'A receipt alone never confirms a job.',
      'measure.lag',
      '≤ 20 ms',
      'single job',
      'The offline host cannot reach the broker.',
      'synced',
      'Stay on this host.',
      'disconnected',
      'The device honors a sync.',
      'Confirmed data can be lost.',
      'challenged',
      'Check the queue after a restart.',
    ])
      expect(rendered.split(phrase)).toHaveLength(2);
    expect(rendered).toContain('component.tasks');
    expect(rendered).toContain('component.storage');
    expect(rendered.includes('enabled')).toBe(withOperation);
    expect(rendered.includes('Preserves')).toBe(withOperation);
  },
);

it('distinguishes a declared dependency part from a modeled call without repeating the part', () => {
  const rendered = text(
    single({
      uses: ['component.store'],
      dependencies: [
        {
          from: 'component.api',
          to: 'component.store',
          purpose: 'Keep accepted jobs.',
          via: ['interface.jobs'],
          observed_import_lines: [3, 8],
          parts: {
            'operation.store::put': { declared: true, declared_callers: ['operation.api::submit'] },
            'state.store::log': { declared: true },
            'operation.store::read': { declared: false, declared_callers: ['operation.api::get'] },
          },
        },
      ],
    }),
  );
  for (const phrase of [
    'component.api',
    'component.store',
    'interface.jobs',
    'Keep accepted jobs.',
    '3, 8',
    'operation.api::submit',
    'operation.api::get',
    'operation.store::put',
    'operation.store::read',
    'state.store::log',
  ]) {
    expect(rendered.split(phrase)).toHaveLength(2);
  }
  expect(rendered.match(/declared/gi)).toHaveLength(2);
  expect(rendered.match(/modeled callers/gi)).toHaveLength(2);
  expect(text(single({ uses: ['component.legacy'] }))).toContain('component.legacy');
});

it('distinguishes code bound to a whole file from a named section', () => {
  const rendered = text(
    single({
      owners: [
        {
          entity: 'component.queue',
          glob: 'crates/ael-engine/src/lib.rs',
          primary: true,
          purpose: 'Records job IDs.',
        },
      ],
      code_bindings: [
        { entity: 'operation.queue::submit', purpose: 'Records job IDs.' },
        {
          entity: 'operation.queue::confirm',
          label: { tag: 'receipt', line: 12 },
          purpose: 'Releases the receipt.',
        },
      ],
    }),
  );
  expect(rendered).toContain('Whole file');
  expect(rendered.split('Records job IDs.')).toHaveLength(2);
  expect(rendered).toContain('@ael-label receipt');
  expect(rendered).toContain('12');
  expect(rendered).toContain('Releases the receipt.');
  expect(rendered).not.toContain('Symbols');
  expect(rendered).not.toContain('Bound verifiers');
});

it('distinguishes a declared binding with no source index from a future file', () => {
  const rendered = text(
    single({
      exists: false,
      anchors: [
        {
          symbol: 'queue::route',
          entities: ['component.queue'],
          lines: [0, 0],
          signature: null,
          pin_state: 'unavailable',
        },
      ],
    }),
  );
  expect(rendered).toContain('unresolved');
  expect(rendered).not.toContain('Prospective');
  expect(rendered).not.toContain('no pin file');
});

it('does not call an existing file prospective when the snapshot lacks its source', () => {
  const rendered = text(
    single({
      exists: false,
      boundaries_enforced: false,
      notes: [{ code: 'source_unavailable', message: 'No source in this snapshot.' }],
      code_bindings: [{ entity: 'operation.queue::submit' }],
    }),
  );
  expect(rendered).toContain('Source unavailable');
  expect(rendered).not.toContain('Prospective');
  expect(rendered).toContain('Unenforced boundaries');
});

it('stamps nothing for an ordinary file, and a prospective one with unenforced boundaries', () => {
  const rendered = text(single());
  expect(rendered).not.toContain('Edit contract');
  expect(rendered).not.toContain('crates/ael-engine/src/lib.rs');
  expect(rendered).not.toMatch(/source|enforced|match/i);
  const future = text(single({ exists: false, boundaries_enforced: false }));
  expect(future).toContain('Prospective');
  expect(future).toContain('Unenforced boundaries');
});

it('stamps an anchor only when its pin state departs from a match', () => {
  const anchor = (pin_state: PinState, symbol: string) => ({
    pin_state,
    entities: ['operation.ael_engine::run_check'],
    lines: [1, 2],
    signature: null,
    symbol,
  });
  const rendered = text(
    single({ anchors: [anchor('match', 'lib::a'), anchor('unpinned', 'lib::b')] }),
  );
  expect(rendered).toContain('not pinned yet');
  expect(rendered).not.toContain('signature pinned');
});

it('names an incomplete symbol index in the reader’s words', () => {
  const rendered = text({ ...single(), corpus_status: 'partial' });
  expect(rendered).toContain('incomplete symbol index');
  expect(rendered).not.toContain('corpus');
});

it('keeps component tests alongside direct evidence', () => {
  const test = { kind: 'file', file: null, line: null };
  const rendered = text(
    single({
      verifiers: [
        { ...test, entity: 'operation.ael_engine::run_check', target: 'tests/direct.rs' },
      ],
      component_verifiers: [{ ...test, entity: 'invariant.all', target: 'tests/inherited.rs' }],
    }),
  );
  expect(rendered).toContain('tests/direct.rs');
  expect(rendered).toContain('tests/inherited.rs');
});

it('marks irrelevant files and their ownership outcome', () => {
  const rendered = text(
    single({
      kind: 'irrelevant',
      ownership: 'irrelevant',
      boundaries_enforced: false,
      owners: [],
      notes: [{ code: 'irrelevant_file', message: 'Classified as irrelevant.' }],
    }),
  );
  expect(rendered).toContain('Irrelevant file');
  expect(rendered).toContain('Irrelevant file (outside ownership and checks)');
});

it('omits symbol ownership for a file owned by one glob', () => {
  const rendered = text(single());
  expect(rendered).toContain('crates/ael-engine/**');
  expect(rendered).not.toContain('Symbol ownership');
  expect(rendered).not.toContain('Unbound');
});

it('shows file and symbol claims and the owner of each declaration in a mixed file', () => {
  const file = 'crates/ael-engine/src/lib.rs';
  const rendered = text(
    single({
      owners: [
        { entity: 'component.engine', glob: '', claim: 'file', file, primary: true },
        {
          entity: 'component.renderer',
          glob: '',
          claim: 'symbol',
          symbols: ['render_contract'],
          primary: true,
          purpose: 'Formats the contract for the terminal.',
        },
      ],
      symbol_owners: [
        { symbol: 'check', lines: [10, 24], owners: ['component.engine'] },
        {
          symbol: 'render_contract',
          lines: [30, 30],
          owners: ['component.renderer'],
          purpose: 'Formats the contract for the terminal.',
        },
      ],
    }),
  );
  expect(rendered).toContain('Symbol ownership');
  expect(rendered).toContain(file);
  expect(rendered.split('render_contract')).toHaveLength(3);
  expect(rendered).toContain('L10–L24');
  expect(rendered).toContain('L30');
  expect(rendered).not.toContain('L30–');
  expect(rendered).toContain('component.renderer');
  expect(rendered.split('Formats the contract for the terminal.')).toHaveLength(2);
  expect(rendered).not.toContain('Unbound');
});

it('flags unclaimed declarations of a partially bound file', () => {
  const rendered = text(
    single({
      owners: [
        {
          entity: 'component.renderer',
          glob: '',
          claim: 'symbol',
          symbols: ['render_contract'],
          primary: true,
        },
      ],
      symbol_owners: [
        { symbol: 'render_contract', lines: [3, 9], owners: ['component.renderer'] },
        { symbol: 'orphan', lines: [12, 14], owners: [] },
      ],
      notes: [
        {
          code: 'unbound_symbols',
          message:
            'Unclaimed production symbol: `orphan`. `ael check` reports `bind/unbound-symbol`.',
        },
      ],
    }),
  );
  expect(rendered).toContain('Unbound symbols');
  expect(rendered).toContain('orphan');
  expect(rendered).toContain('L12–L14');
  expect(rendered.split('bind/unbound-symbol')).toHaveLength(2);
});
