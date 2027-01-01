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
      const shown = new Set([
        ...flat(system.nodes).map((n) => n.key),
        ...system.rail.flatMap((g) => g.keys),
      ]);
      expect([...system.standsFor].filter(([, node]) => !shown.has(node))).toEqual([]);
    });

    it(`${ws}: system edges join drawn nodes, uses and forbids between components`, () => {
      const drawn = new Set(flat(system.nodes).map((n) => n.key));
      const ends = new Set(system.edges.flatMap((edge) => [edge.src, edge.dst]));
      expect(ends.difference(drawn)).toEqual(new Set());

      const forbids = system.edges.filter((edge) => edge.rel === 'forbids');
      const uses = system.edges.filter((edge) => edge.rel === 'uses');
      const boundaryEnds = [...uses, ...forbids].flatMap((edge) => [edge.src, edge.dst]);
      expect(boundaryEnds.filter((key) => !key.startsWith('component.'))).toEqual([]);
      expect(forbids.filter((edge) => edge.upper !== undefined)).toEqual([]);
    });

    it(`${ws}: a scope draws its interior, and every edge leaving it ends at a stub`, () => {
      for (const componentKey of components) {
        const scopeProjection = project(graph, { kind: 'scope', component: componentKey });
        const nodes = new Map(scopeProjection.nodes.map((n) => [n.key, n]));
        const interior = new Set(interiorOf(graph, componentKey));
        for (const key of interior) {
          expect(nodes.get(key)?.stub, `${componentKey}: ${key}`).toBe(false);
        }
        for (const edge of scopeProjection.edges) {
          const src = nodes.get(edge.src);
          const dst = nodes.get(edge.dst);
          expect(src !== undefined && dst !== undefined, `${componentKey}: ${edge.id}`).toBe(true);
          // An edge never runs stub to stub: one end is always inside the component.
          expect(src?.stub === true && dst?.stub === true, `${componentKey}: ${edge.id}`).toBe(
            false,
          );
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
    expect(system.nodes.map((n) => n.key)).not.toContain('component.aof');
  });

  it('rolls an operation up to its component at the system level', () => {
    const graph = fixtureGraph('self');
    const system = project(graph, { kind: 'system' });
    expect(system.standsFor.get('operation.run_check')).toBe('component.ael_engine');
  });

  it('draws the use of an interface to the interface, and to what implements it with interfaces off', () => {
    const caller: EntityKey = { kind: 'component', id: 'caller' };
    const store: EntityKey = { kind: 'component', id: 'store' };
    const jobs: EntityKey = { kind: 'interface', id: 'jobs' };
    const edges: Edge[] = [
      { src: caller, rel: 'uses', dst: jobs },
      { src: store, rel: 'implements', dst: jobs },
      // What implements an interface needs no second line for using it.
      { src: store, rel: 'uses', dst: jobs },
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
    expect(drawn(false)).toEqual(['component.caller uses component.store']);
  });

  it('routes no use that a longer path implies, unless the use crosses privilege levels', () => {
    const [app, service, kernel] = ['app', 'service', 'kernel'].map(
      (id): EntityKey => ({ kind: 'component', id }),
    );
    expect.assert(
      app !== undefined && service !== undefined && kernel !== undefined,
      'the system has three components',
    );
    const edges: Edge[] = [
      { src: app, rel: 'uses', dst: service },
      { src: service, rel: 'uses', dst: kernel },
      { src: app, rel: 'uses', dst: kernel },
    ];
    const routed = (kernelPrivilege: 'internal' | 'privileged') => {
      const graph = buildGraph({
        view: 'query',
        query: '',
        matches: [app, service, kernel].map((key) => ({
          entity: {
            key,
            title: key.id,
            statement: 'Fixture.',
            body: { Component: { external: false } },
          },
          security_binding: {
            privilege: key === kernel ? kernelPrivilege : ('internal' as const),
          },
          outgoing: edges.filter((e) => e.src === key),
          incoming: edges.filter((e) => e.dst === key),
        })),
      });
      return project(graph, { kind: 'system' })
        .edges.filter((edge) => edge.route)
        .map((edge) => edge.id)
        .sort();
    };
    const chain = [
      'component.app uses component.service',
      'component.service uses component.kernel',
    ];
    expect(routed('internal')).toEqual(chain);
    expect(routed('privileged')).toEqual(['component.app uses component.kernel', ...chain]);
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
