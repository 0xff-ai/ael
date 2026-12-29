import { expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { MapReport } from '../ael/schema';
import { renderInWorkspace } from '../testing/render';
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

const graph = buildGraph({
  view: 'query',
  query: '',
  matches: [
    {
      entity: {
        key: { kind: 'component', id: 'ael_cli' },
        title: 'CLI',
        statement: 'The command line.',
        body: { Component: { external: false } },
      },
    },
  ],
});

const renderMap = (map: MapReport) => renderInWorkspace(<MapView map={map} />, { graph });

it('shows every rule, and leaves component boundaries to the overview', async () => {
  const map = baseMap();
  const view = await renderMap(map);
  const rules = view.getByRole('listitem').elements();
  expect(rules.map((rule) => rule.textContent)).toEqual(
    map.invariants?.map(({ entity, statement }) =>
      expect.toSatisfy((text: string) => text.includes(entity) && text.includes(statement)),
    ),
  );
  for (const component of map.components) {
    expect(view.element().querySelector(`[data-ref="component.${component.id}"]`)).toBeNull();
    expect(view.element()).not.toMatchTextContent(component.statement);
    for (const glob of component.owns ?? []) {
      expect(view.element()).not.toMatchTextContent(glob);
    }
  }
});

it('shows no inventory counts: the totals never change what is rendered', async () => {
  const map = baseMap();
  const facets = { ...map.facets, intent: 1, architecture: 2, behavior: 3, reasoning: 5 };
  const view = await renderMap(map);
  const recounted = await renderMap({ ...map, facets, total_entities: 11, local_invariants: 0 });
  expect(recounted.element().textContent).toBe(view.element().textContent);
});

it('tells the pin statuses apart', async () => {
  const texts = new Set<string>();
  for (const pin_status of ['present', 'missing', 'unreadable'] as const) {
    texts.add((await renderMap({ ...baseMap(), pin_status })).element().textContent);
  }
  expect(texts.size).toBe(3);
});

it('keeps the active modes, premise and workload with the rule they limit', async () => {
  const view = await renderMap({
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
  const ofOffline = ['component.tasks', 'disconnected'];
  const ofDurable = [
    'A receipt alone never confirms a job.',
    'local',
    'remote',
    'assumption.storage',
  ];
  const details = [...ofOffline, ...ofDurable];
  const rules = view.getByRole('listitem').elements();
  const shown = rules.map((rule) => details.filter((detail) => rule.textContent.includes(detail)));
  expect(shown).toEqual([ofOffline, ofDurable]);
});
