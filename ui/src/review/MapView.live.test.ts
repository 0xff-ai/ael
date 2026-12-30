import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { MapReport } from '../ael/schema';
import { WorkspaceScope } from '../atoms';
import { fixtureGraph } from '../testing/live';
import { attributeValues, textOf } from '../testing/markup';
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
    requirements: { ids: [] },
    decisions: { ids: [] },
    flows: { ids: ['preview'] },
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

it('shows every rule, and leaves component boundaries to the overview', () => {
  const map = baseMap();
  const html = render(map);
  const text = textOf(html);
  for (const rule of map.invariants ?? []) {
    expect(text).toContain(rule.entity);
    expect(text).toContain(rule.statement);
  }
  for (const component of map.components) {
    expect(attributeValues(html, 'data-ref')).not.toContain(`component.${component.id}`);
    expect(text).not.toContain(component.statement);
    for (const glob of component.owns ?? []) {
      expect(text).not.toContain(glob);
    }
  }
});

it('shows no inventory counts: the totals never change what is rendered', () => {
  const map = baseMap();
  const facets = { ...map.facets, intent: 1, architecture: 2, behavior: 3, reasoning: 5 };
  expect(render({ ...map, facets, total_entities: 11, local_invariants: 0 })).toBe(render(map));
});

it('tells the pin statuses apart', () => {
  const statuses = ['present', 'missing', 'unreadable'] as const;
  const rendered = statuses.map((pin_status) => render({ ...baseMap(), pin_status }));
  expect(new Set(rendered).size).toBe(statuses.length);
});

it('keeps the active modes, premise and workload with the rule they limit', () => {
  const text = textOf(
    render({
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
    }),
  );
  const [offline, durable] = text.split('invariant.durable');
  const ofOffline = ['component.tasks', 'disconnected'];
  const ofDurable = [
    'A receipt alone never confirms a job.',
    'local',
    'remote',
    'assumption.storage',
  ];
  for (const detail of ofOffline) {
    expect(offline).toContain(detail);
    expect(durable).not.toContain(detail);
  }
  for (const detail of ofDurable) {
    expect(durable).toContain(detail);
    expect(offline).not.toContain(detail);
  }
});
