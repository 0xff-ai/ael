import { describe, expect, it } from 'vitest';
import { fixtureGraph } from '../testing/live';
import {
  flowSteps,
  hasTrust,
  highlightOf,
  markWords,
  rollMarks,
  spotClass,
  spotlightOf,
  trustCrossings,
  trustOf,
  visibleEdges,
} from './focus';
import { project } from './projection';

const system = (ws: string) => project(fixtureGraph(ws), { kind: 'system' });

describe('flowSteps', () => {
  it('lists a flow’s entity steps in order, skipping prose steps and non-flows', () => {
    expect(flowSteps(fixtureGraph('self'), 'flow.check_pipeline')).toEqual([
      'operation.load_workspace',
      'operation.build_and_check_graph',
      'operation.extract_and_index',
      'operation.run_check',
    ]);
    expect(flowSteps(fixtureGraph('redis'), 'flow.command_lifecycle')).toEqual([
      'operation.key_write_cmd',
    ]);
    expect(flowSteps(fixtureGraph('self'), 'component.ael_engine')).toEqual([]);
  });
});

describe('highlightOf', () => {
  it('numbers a flow’s steps on the components they roll up to', () => {
    const h = highlightOf(fixtureGraph('self'), system('self'), 'flow.check_pipeline');
    expect(Object.fromEntries(h.steps)).toEqual({
      'component.ael_kcl': [1],
      'component.ael_model': [2],
      'component.ael_ast': [3],
      'component.ael_engine': [4],
    });
    expect(h.keys).toContain('flow.check_pipeline');
    // An invariant lights what it scopes and what preserves it.
    const aof = highlightOf(fixtureGraph('redis'), system('redis'), 'invariant.aof_always_durable');
    expect(aof.keys).toContain('component.aof');
    expect(aof.keys).toContain('flow.before_sleep');
    expect(aof.steps.size).toBe(0);
    // A step that is a component is numbered on that component.
    const stripe = highlightOf(
      fixtureGraph('stripe'),
      system('stripe'),
      'flow.charge_with_recovery_points',
    );
    expect(stripe.steps.get('component.card_vault')).toEqual([2]);
    expect(stripe.steps.get('component.api_gateway')).toEqual([4]);
  });

  it('lights a drawn node’s own edges, their other ends and the rail entries bearing on it', () => {
    const projection = system('self');
    const h = highlightOf(fixtureGraph('self'), projection, 'component.ael_engine');
    const own = projection.edges.filter(
      (edge) => edge.src === 'component.ael_engine' || edge.dst === 'component.ael_engine',
    );
    expect(own.length).toBeGreaterThan(0);
    expect(Array.from(h.edges).sort()).toEqual(own.map((edge) => edge.id).sort());
    const ends = own.flatMap((edge) => [edge.src, edge.dst]);
    expect([...h.keys]).toEqual(expect.arrayContaining(ends));

    const aof = highlightOf(fixtureGraph('redis'), system('redis'), 'component.aof');
    expect(aof.keys).toContain('invariant.aof_always_durable');
    expect(aof.keys).toContain('invariant.deterministic_propagation');
  });

  it('lights, for a component closed into a container, only the edges that carry its relations', () => {
    const projection = system('self');
    expect(projection.standsFor.get('component.delivery')).toBe('component.cli_and_dist');
    const h = highlightOf(fixtureGraph('self'), projection, 'component.delivery');
    expect([...h.edges]).toEqual(['component.cli_and_dist uses component.node_fs']);
    expect([...h.keys]).toEqual(['component.cli_and_dist', 'component.node_fs']);
  });

  it('lights an operation as its component, and nothing for an unknown key', () => {
    const h = highlightOf(fixtureGraph('self'), system('self'), 'operation.run_check');
    expect(h.keys).toContain('component.ael_engine');
    expect(highlightOf(fixtureGraph('self'), system('self'), 'component.nope').keys.size).toBe(0);
  });
});

describe('spotlightOf', () => {
  const projection = system('self');
  const root = 'operation.run_check';
  const sets = {
    full: [root, 'state.engine_session', 'component.ael_model', 'invariant.x'],
    essential: [root],
  };
  const spot = spotlightOf(projection, root, { ...sets, scope: 'essential' });

  it('classes the root, full-only entities and what the envelope never reached', () => {
    // The root’s node reads as the root even when it also stands for kept entities.
    expect(spotClass(spot, 'component.ael_engine')).toBe('root');
    expect(spotClass(spot, 'component.ael_model')).toBe('related');
    const full = spotlightOf(projection, root, { ...sets, scope: 'full' });
    expect(spotClass(full, 'component.ael_model')).toBe('kept');
    expect(spotClass(spot, 'component.ael_cli')).toBe('out');
    expect([...spot.essential]).toEqual(['component.ael_engine']);
  });

  it('keeps a node any of whose entities are in scope', () => {
    const spotlight = spotlightOf(projection, 'component.ael_cli', {
      full: ['component.ael_cli', 'operation.run_check', 'component.ael_engine'],
      essential: ['component.ael_cli', 'operation.run_check'],
      scope: 'essential',
    });
    expect(spotClass(spotlight, 'component.ael_engine')).toBe('kept');
  });
});

describe('rollMarks', () => {
  const projection = system('self');

  it('sums findings and keeps a node’s own change over a member’s', () => {
    const marks = rollMarks(projection, {
      on: new Set(['health', 'diff']),
      health: new Map([
        ['operation.run_check', 2],
        ['component.ael_engine', 1],
      ]),
      diff: new Map([
        ['operation.run_check', 'added'],
        ['component.ael_engine', 'renamed'],
      ]),
    });
    expect(marks.get('component.ael_engine')).toEqual({
      findings: 3,
      diff: 'renamed',
      pinned: false,
    });
  });

  it('shows a member’s change on its component, and marks nothing when no mark is on', () => {
    const marks = rollMarks(projection, {
      on: new Set(['diff', 'pinned']),
      diff: new Map([['operation.run_check', 'added']]),
      pinned: new Map([['operation.run_check', new Set(['signature' as const])]]),
    });
    expect(marks.get('component.ael_engine')).toEqual({
      findings: 0,
      diff: 'amended',
      pinned: true,
    });
    expect(rollMarks(projection, { on: new Set() }).size).toBe(0);
  });

  it('gives each mark that is on its own words, and none to a node without marks', () => {
    const words = markWords({ findings: 2, diff: 'added', pinned: true });
    expect(new Set(words).size).toBe(3);
    expect(markWords({ findings: 2, pinned: false })).toEqual(words.slice(0, 1));
    expect(markWords({ findings: 0, pinned: true })).toEqual(words.slice(2));
    expect(markWords({ findings: 0, pinned: false })).toEqual([]);
    expect(markWords(undefined)).toEqual([]);
  });
});

describe('visibleEdges', () => {
  it('hides forbids without the boundaries overlay, and nothing else', () => {
    const projection = system('self');
    const shown = visibleEdges(projection.edges, new Set());

    expect(shown.map((edge) => edge.rel)).not.toContain('forbids');
    expect(shown.length).toBe(projection.edges.filter((edge) => edge.rel !== 'forbids').length);
    expect(visibleEdges(projection.edges, new Set(['boundaries']))).toEqual(projection.edges);
  });
});

describe('trust', () => {
  it('reads glyphs from security bindings, and nothing where there are none', () => {
    const graph = fixtureGraph('kubernetes');
    expect(trustOf(graph, 'component.etcd')).toEqual(['privileged']);
    expect(trustOf(graph, 'component.container_runtime')).toEqual(['untrusted']);
    expect(hasTrust(graph)).toBe(true);
    expect(hasTrust(fixtureGraph('redis'))).toBe(false);
  });

  it('flags drawn edges between different privilege levels', () => {
    const graph = fixtureGraph('kubernetes');
    const projection = project(graph, { kind: 'system' });
    const crossing = trustCrossings(graph, projection.edges);
    for (const id of crossing) {
      const edge = projection.edges.find((x) => x.id === id);
      const srcPrivilege = graph.get(edge?.src ?? '')?.security_binding?.privilege;
      const dstPrivilege = graph.get(edge?.dst ?? '')?.security_binding?.privilege;
      expect(
        srcPrivilege !== undefined && dstPrivilege !== undefined && srcPrivilege !== dstPrivilege,
        id,
      ).toBe(true);
    }
    expect([...crossing]).toContain('component.kubelet uses component.container_runtime');
  });
});
