import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { MapReport } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { fixtureGraph } from '../testing/live';
import { MapView } from './MapView';

const baseMap = (): MapReport => ({
  system: 'AEL',
  corpus_status: 'complete',
  total_entities: 137,
  facets: {
    intent: 37,
    architecture: 42,
    behavior: 39,
    reasoning: 19,
    requirements: { ids: [], omitted: 0 },
    decisions: { ids: [], omitted: 0 },
    flows: { ids: ['preview'], omitted: 0 },
  },
  unverified_gaps: 0,
  pin_status: 'present',
  components: [
    {
      id: 'ael_cli',
      owns: ['crates/ael-cli/**'],
      forbids: ['ael_ast'],
      statement: 'The command line.',
    },
  ],
  invariants: [
    {
      entity: 'invariant.pure_model',
      category: 'consistency',
      statement: 'The model stays pure.',
    },
    { entity: 'invariant.safe_io', category: 'safety', statement: 'Confine workspace reads.' },
  ],
  local_invariants: 4,
  forbidden_effects: [{ entity: 'flow.preview', effects: ['unsafe'] }],
});

const render = (map: MapReport) =>
  renderToStaticMarkup(
    createElement(WorkspaceScope, {
      ws: 'self',
      graph: fixtureGraph('self'),
      links: 'inert',
      // biome-ignore lint/correctness/noChildrenProp: React’s createElement types require this prop here.
      children: createElement(MapView, { map }),
    }),
  ).replaceAll(/<[^>]+>/g, '');

it('renders the pin status and the rule statements, without the boundaries the overview draws', () => {
  const rendered = render(baseMap());
  expect(rendered).toContain('Pins');
  expect(rendered).toContain('present (unverified)');
  expect(rendered).toContain('The model stays pure.');
  expect(rendered).toContain('Confine workspace reads.');
  expect(rendered).toContain('flow.preview');
  expect(rendered).toContain('unsafe');
  // Component boundaries are the overview's matrix, not repeated here.
  expect(rendered).not.toContain('crates/ael-cli/**');
  expect(rendered).not.toContain('The command line.');
  // Counts and the agent's next step are for the CLI, not the Workbench.
  expect(rendered).not.toContain('137');
  expect(rendered).not.toContain('4');
  expect(rendered).not.toContain('ael contract');
});

it('keeps the active modes, premise and workload with the rule they limit', () => {
  const rendered = render({
    ...baseMap(),
    invariants: [
      {
        entity: 'invariant.offline',
        statement: 'Keep the job on this host.',
        scope: ['tasks'],
        holds_in: [{ mode: ['disconnected'] }],
      },
      {
        entity: 'invariant.durable',
        statement: 'Wait for sync.',
        description: 'A receipt alone never confirms a job.',
        holds_in: [{ mode: ['local', 'remote'] }],
        assumes: ['assumption.storage'],
      },
    ],
  });
  const [offline, durable] = rendered.split('Wait for sync.');
  expect(offline).toContain('component.tasks');
  expect(offline).toContain('disconnected');
  expect(offline).not.toContain('assumption.storage');
  for (const detail of [
    'A receipt alone never confirms a job.',
    'Holds only when',
    'mode',
    'remote',
    'local',
    'assumption.storage',
  ]) {
    expect(durable).toContain(detail);
  }
});
