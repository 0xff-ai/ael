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
  it('lists a flow’s entity steps in order, skipping prose steps', () => {
    expect(flowSteps(fixtureGraph('self'), 'flow.check_pipeline')).toEqual([
      'operation.ael_kcl::load_workspace',
      'operation.ael_model::build_and_check_graph',
      'operation.ael_ast::extract_and_index',
      'operation.ael_engine::run_check',
    ]);
    expect(flowSteps(fixtureGraph('redis'), 'flow.command_lifecycle')).toEqual([
      'operation.command_table::key_write_cmd',
    ]);
  });

  it('reads nothing from a non-flow', () => {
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
    expect(h.keys.has('flow.check_pipeline')).toBe(true);
    expect(h.keys.has('component.ael_model')).toBe(true);
  });

  it('marks a step that is a component on that component', () => {
    const h = highlightOf(
      fixtureGraph('stripe'),
      system('stripe'),
      'flow.charge_with_recovery_points',
    );
    expect(h.steps.get('component.card_vault')).toEqual([2]);
    expect(h.steps.get('component.api_gateway')).toEqual([4]);
  });

  it('lights what an invariant scopes and what preserves it', () => {
    const h = highlightOf(fixtureGraph('redis'), system('redis'), 'invariant.aof_always_durable');
    expect(h.keys.has('component.aof')).toBe(true);
    // Preserved by a flow: the rail entry lights too.
    expect(h.keys.has('flow.before_sleep')).toBe(true);
    expect(h.steps.size).toBe(0);
  });

  it('lights a drawn node’s own edges and their other ends', () => {
    const p = system('self');
    const h = highlightOf(fixtureGraph('self'), p, 'component.ael_engine');
    const own = p.edges.filter(
      (e) => e.src === 'component.ael_engine' || e.dst === 'component.ael_engine',
    );
    expect(own.length).toBeGreaterThan(0);
    expect([...h.edges].sort()).toEqual(own.map((e) => e.id).sort());
    for (const e of own) expect(h.keys.has(e.src) && h.keys.has(e.dst)).toBe(true);
  });

  it('lights the rail entries bearing on a drawn node', () => {
    const p = system('redis');
    const h = highlightOf(fixtureGraph('redis'), p, 'component.aof');
    expect(h.keys.has('invariant.aof_always_durable')).toBe(true);
    expect(h.keys.has('invariant.deterministic_propagation')).toBe(true);
  });

  it('lights an operation as its component at the system level', () => {
    const h = highlightOf(fixtureGraph('self'), system('self'), 'operation.ael_engine::run_check');
    expect(h.keys.has('component.ael_engine')).toBe(true);
  });

  it('lights nothing for an unknown key', () => {
    expect(highlightOf(fixtureGraph('self'), system('self'), 'component.nope').keys.size).toBe(0);
  });
});

describe('spotlightOf', () => {
  const p = system('self');
  const root = 'operation.ael_engine::run_check';
  const spot = spotlightOf(p, root, {
    envelope: [root, 'state.ael_engine::engine_session', 'component.ael_model', 'invariant.x'],
    included: [root, 'state.ael_engine::engine_session'],
    mandatory: [root],
  });

  it('classes the root’s node as the root, even when it also stands for kept entities', () => {
    expect(spotClass(spot, 'component.ael_engine')).toBe('root');
  });

  it('sheds what the envelope holds and the budget drops', () => {
    expect(spotClass(spot, 'component.ael_model')).toBe('shed');
  });

  it('leaves what the envelope never reached out', () => {
    expect(spotClass(spot, 'component.ael_cli')).toBe('out');
  });

  it('rolls the mandatory set up onto drawn nodes', () => {
    expect([...spot.mandatory]).toEqual(['component.ael_engine']);
  });

  it('keeps a node any of whose entities the budget keeps', () => {
    const s = spotlightOf(p, 'component.ael_cli', {
      envelope: ['component.ael_cli', 'operation.ael_engine::run_check', 'component.ael_engine'],
      included: ['component.ael_cli', 'operation.ael_engine::run_check'],
      mandatory: ['component.ael_cli'],
    });
    expect(spotClass(s, 'component.ael_engine')).toBe('kept');
  });
});

describe('rollMarks', () => {
  const p = system('self');

  it('sums findings and keeps a node’s own change over a member’s', () => {
    const marks = rollMarks(p, {
      on: new Set(['health', 'diff']),
      health: new Map([
        ['operation.ael_engine::run_check', 2],
        ['component.ael_engine', 1],
      ]),
      diff: new Map([
        ['operation.ael_engine::run_check', 'added'],
        ['component.ael_engine', 'renamed'],
      ]),
    });
    expect(marks.get('component.ael_engine')).toEqual({
      findings: 3,
      diff: 'renamed',
      locked: false,
    });
  });

  it('shows a member’s change on its component as amended', () => {
    const marks = rollMarks(p, {
      on: new Set(['diff', 'locked']),
      diff: new Map([['operation.ael_engine::run_check', 'added']]),
      locked: new Map([['operation.ael_engine::run_check', new Set(['signature' as const])]]),
    });
    expect(marks.get('component.ael_engine')).toEqual({
      findings: 0,
      diff: 'amended',
      locked: true,
    });
  });

  it('marks nothing when no mark is on', () => {
    expect(rollMarks(p, { on: new Set() }).size).toBe(0);
  });

  it('says the marks in words', () => {
    expect(markWords({ findings: 2, diff: 'added', locked: true })).toEqual([
      '2 findings',
      'added',
      'locked',
    ]);
    expect(markWords({ findings: 1, locked: false })).toEqual(['1 finding']);
    expect(markWords(undefined)).toEqual([]);
  });
});

describe('visibleEdges', () => {
  const p = system('self');

  it('hides forbids without the boundaries overlay, and nothing else', () => {
    const shown = visibleEdges(p.edges, new Set());
    expect(shown.some((e) => e.rel === 'forbids')).toBe(false);
    expect(shown.length).toBe(p.edges.filter((e) => e.rel !== 'forbids').length);
    expect(visibleEdges(p.edges, new Set(['boundaries']))).toEqual(p.edges);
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
    const p = project(graph, { kind: 'system' });
    const crossing = trustCrossings(graph, p.edges);
    for (const id of crossing) {
      const e = p.edges.find((x) => x.id === id);
      const a = graph.get(e?.src ?? '')?.security_binding?.privilege;
      const b = graph.get(e?.dst ?? '')?.security_binding?.privilege;
      expect(a !== undefined && b !== undefined && a !== b, id).toBe(true);
    }
    expect([...crossing]).toContain('component.kubelet uses component.container_runtime');
  });
});
