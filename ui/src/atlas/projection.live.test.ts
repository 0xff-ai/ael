import { describe, expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { Edge } from '../ael/schema';
import { GRAPH_WORKSPACES } from '../diagrams/testing';
import { fixtureGraph } from '../testing/live';
import type { AtlasNode } from './projection';
import { interiorOf, levelOf, project, systemView } from './projection';

const flat = (nodes: readonly AtlasNode[]): AtlasNode[] =>
  nodes.flatMap((n) => [n, ...flat(n.members)]);

describe('atlas projection', () => {
  for (const ws of GRAPH_WORKSPACES) {
    const graph = fixtureGraph(ws);
    const system = project(graph, { kind: 'system' });
    const components = graph.byKind('component').map((c) => keyOf(c.entity.key));

    it(`${ws}: drops nothing (expanded system, rail and the interiors cover every entity)`, () => {
      const expanded = project(graph, { kind: 'system' }, systemView(graph, 'all', true));
      const covered = new Set([
        ...flat(expanded.nodes).map((n) => n.key),
        ...expanded.rail.flatMap((g) => g.keys),
        ...components.flatMap((c) => interiorOf(graph, c)),
      ]);
      const missing = graph.all.map((d) => keyOf(d.entity.key)).filter((k) => !covered.has(k));
      expect(missing).toEqual([]);
    });

    it(`${ws}: every system entity stands for a drawn node or a rail entry`, () => {
      const drawn = new Set(flat(system.nodes).map((n) => n.key));
      const rail = new Set(system.rail.flatMap((g) => g.keys));
      for (const [entity, node] of system.standsFor) {
        expect(drawn.has(node) || rail.has(node), `${entity} -> ${node}`).toBe(true);
      }
    });

    it(`${ws}: system edges join drawn nodes, uses and forbids between components`, () => {
      const drawn = new Set(flat(system.nodes).map((n) => n.key));
      for (const e of system.edges) {
        expect(drawn.has(e.src) && drawn.has(e.dst), e.id).toBe(true);
        if (e.rel === 'uses' || e.rel === 'forbids') {
          expect(e.src.startsWith('component.') && e.dst.startsWith('component.'), e.id).toBe(true);
        }
        if (e.rel === 'forbids') {
          expect(e.upper, e.id).toBeUndefined();
        }
      }
    });

    it(`${ws}: a scope draws its interior, and every edge leaving it ends at a stub`, () => {
      for (const c of components) {
        const p = project(graph, { kind: 'scope', component: c });
        const nodes = new Map(p.nodes.map((n) => [n.key, n]));
        const interior = new Set(interiorOf(graph, c));
        for (const key of interior) {
          expect(nodes.get(key)?.stub, `${c}: ${key}`).toBe(false);
        }
        for (const e of p.edges) {
          const src = nodes.get(e.src);
          const dst = nodes.get(e.dst);
          expect(src !== undefined && dst !== undefined, `${c}: ${e.id}`).toBe(true);
          // An edge never runs stub to stub: one end is always inside the component.
          expect(src?.stub === true && dst?.stub === true, `${c}: ${e.id}`).toBe(false);
        }
      }
    });
  }

  it('nests child components in their parent at the system level', () => {
    const graph = fixtureGraph('redis');
    const system = project(graph, { kind: 'system' });
    const persistence = system.nodes.find((n) => n.key === 'component.persistence');
    expect(persistence?.members.map((m) => m.key).sort()).toEqual([
      'component.aof',
      'component.rdb',
    ]);
    expect(system.nodes.some((n) => n.key === 'component.aof')).toBe(false);
  });

  it('rolls an operation up to its component at the system level', () => {
    const graph = fixtureGraph('self');
    const system = project(graph, { kind: 'system' });
    expect(system.standsFor.get('operation.run_check')).toBe('component.ael_engine');
  });

  it('draws the use of an interface to the interface, and never to its implementer', () => {
    const caller: EntityKey = { kind: 'component', id: 'caller' };
    const store: EntityKey = { kind: 'component', id: 'store' };
    const jobs: EntityKey = { kind: 'interface', id: 'jobs' };
    const edges: Edge[] = [
      { src: caller, rel: 'uses', dst: jobs },
      { src: store, rel: 'implements', dst: jobs },
    ];
    const graph = buildGraph({
      view: 'query',
      query: '',
      matches: [caller, store, jobs].map((key) => ({
        entity: {
          key,
          title: key.id,
          statement: 'Fixture.',
          body:
            key.kind === 'interface'
              ? { Interface: { mechanism: 'api' as const } }
              : { Component: { external: false } },
        },
        outgoing: edges.filter((e) => e.src === key),
        incoming: edges.filter((e) => e.dst === key),
      })),
    });
    const drawn = (ports: boolean) =>
      project(graph, { kind: 'system' }, systemView(graph, undefined, ports)).edges.map(
        (e) => e.id,
      );
    expect(drawn(true).sort()).toEqual([
      'component.caller uses_interface interface.jobs',
      'component.store implements interface.jobs',
    ]);
    expect(drawn(false)).toEqual([]);
  });

  it('reads a scope only when it names a component', () => {
    const graph = fixtureGraph('self');
    expect(levelOf(graph, 'component.ael_engine')).toEqual({
      kind: 'scope',
      component: 'component.ael_engine',
    });
    expect(levelOf(graph, 'operation.run_check')).toEqual({ kind: 'system' });
    expect(levelOf(graph, 'component.nope')).toEqual({ kind: 'system' });
    // Nothing inside to draw.
    expect(interiorOf(graph, 'component.gix')).toEqual([]);
    expect(levelOf(graph, 'component.gix')).toEqual({ kind: 'system' });
    expect(levelOf(graph, undefined)).toEqual({ kind: 'system' });
  });
});
