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
  lock_status: 'present',
  components: [
    {
      id: 'ael_cli',
      owns: ['crates/ael-cli/**'],
      forbids: ['ael_ast'],
      statement: 'The command line.',
    },
  ],
  constraints: [
    {
      entity: 'constraint.pure_model',
      category: 'architecture',
      statement: 'The model stays pure.',
    },
  ],
  invariants: [
    { entity: 'invariant.safe_io', category: 'safety', statement: 'Confine workspace reads.' },
  ],
  local_invariants: 4,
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
  );

it('renders the lock and the rule statements, without the boundaries the overview draws', () => {
  const rendered = render(baseMap()).replaceAll(/<[^>]+>/g, '');
  expect(rendered).toContain('present (unverified)');
  expect(rendered).toContain('The model stays pure.');
  expect(rendered).toContain('Confine workspace reads.');
  // Component boundaries are the overview's matrix, not repeated here.
  expect(rendered).not.toContain('crates/ael-cli/**');
  expect(rendered).not.toContain('The command line.');
  // Counts and the agent's next step are for the CLI, not the Workbench.
  expect(rendered).not.toContain('137');
  expect(rendered).not.toContain('4');
  expect(rendered).not.toContain('ael contract');
});

it('names a missing lock and an incomplete spec plainly', () => {
  const rendered = render({
    ...baseMap(),
    lock_status: 'missing',
    corpus_status: 'partial',
  }).replaceAll(/<[^>]+>/g, '');
  expect(rendered).toContain('missing');
  expect(rendered).toContain('incomplete');
  expect(rendered).not.toMatch(/corpus|partial|unverified/i);
});
