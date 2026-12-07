import { describe, expect, it } from 'vitest';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { entitiesOf, ORDERS, orderDocument, type Section, sectionPath } from './order';

const graphs = WORKSPACES.map((ws) => [ws, fixtureGraph(ws)] as const);

const keys = (sections: Section[]): string[] =>
  entitiesOf(sections).map((d) => keyOf(d.entity.key));

const find = (sections: Section[], id: string): Section | undefined => {
  for (const s of sections) {
    if (s.id === id) return s;
    const inner = find(s.sections, id);
    if (inner !== undefined) return inner;
  }
  return undefined;
};

describe('orderDocument', () => {
  describe.each(graphs)('%s', (_, graph) => {
    it.each(ORDERS)('places every entity exactly once in %s order', (order) => {
      const placed = keys(orderDocument(graph, order));
      expect(new Set(placed).size).toBe(placed.length);
      expect([...placed].sort()).toEqual(graph.all.map((d) => keyOf(d.entity.key)).sort());
    });

    it.each(ORDERS)('leaves no empty section in %s order', (order) => {
      const walk = (s: Section): void => {
        expect(s.lead !== undefined || s.items.length > 0 || s.sections.length > 0).toBe(true);
        s.sections.forEach(walk);
      };
      orderDocument(graph, order).forEach(walk);
    });

    it('layer order is layer › kind, entities in graph order', () => {
      expect(keys(orderDocument(graph, 'layer'))).toEqual(
        graph.all.map((d) => keyOf(d.entity.key)),
      );
      for (const layer of orderDocument(graph, 'layer')) {
        expect(layer.items).toEqual([]);
        for (const kind of layer.sections) {
          expect(kind.items.every((d) => d.entity.key.kind === kind.kind)).toBe(true);
        }
      }
    });

    it('component order nests what the graph says a component owns', () => {
      const sections = orderDocument(graph, 'component');
      for (const d of graph.all) {
        const key = d.entity.key;
        const path = sectionPath(sections, keyOf(key));
        const home = path.at(-1);
        const owner = ownerOf(graph, keyOf(key));
        if (key.kind === 'component') {
          // A component leads its own section, nested in its parent's.
          expect(home?.lead?.entity.key).toEqual(key);
          const parent = path.at(-2)?.lead;
          const declared = graph.outgoing(key, 'parent')[0]?.dst;
          if (declared !== undefined && graph.get(declared) !== undefined) {
            expect(parent?.entity.key).toEqual(declared);
          } else expect(path).toHaveLength(1);
        } else if (owner !== undefined) {
          expect(home?.lead?.entity.key).toEqual(owner);
          expect(home?.items.map((i) => keyOf(i.entity.key))).toContain(keyOf(key));
        } else {
          expect(path.every((s) => s.lead === undefined)).toBe(true);
        }
      }
    });

    it('file order groups by source file in line order', () => {
      for (const s of orderDocument(graph, 'file')) {
        const lines = s.items.map((d) => d.entity.loc?.line ?? 0);
        expect(lines).toEqual([...lines].sort((a, b) => a - b));
        expect(s.items.every((d) => (d.entity.loc?.file ?? null) === s.file)).toBe(true);
      }
    });
  });

  it('nests child components under their parent (redis)', () => {
    const redis = fixtureGraph('redis');
    const child = redis.all.find((d) => redis.outgoing(d.entity.key, 'parent').length > 0);
    expect(child).toBeDefined();
    if (child === undefined) return;
    const path = sectionPath(orderDocument(redis, 'component'), keyOf(child.entity.key));
    expect(path).toHaveLength(2);
  });

  it('section ids are unique within an order', () => {
    for (const [, graph] of graphs) {
      for (const order of ORDERS) {
        const ids: string[] = [];
        const walk = (s: Section) => {
          ids.push(s.id);
          s.sections.forEach(walk);
        };
        orderDocument(graph, order).forEach(walk);
        expect(new Set(ids).size).toBe(ids.length);
        expect(find(orderDocument(graph, order), ids[0] ?? '')).toBeDefined();
      }
    }
  });
});

/** The component an entity belongs to by the graph's own edges, if any. */
function ownerOf(graph: Graph, key: string) {
  const d = graph.get(key);
  if (d === undefined) return undefined;
  const k = d.entity.key;
  if (k.kind === 'state' || k.kind === 'operation' || k.kind === 'config') {
    return graph.outgoing(k, 'component')[0]?.dst;
  }
  if (k.kind === 'interface') {
    return graph.all.find((c) =>
      graph.outgoing(c.entity.key, 'implements').some((e) => keyOf(e.dst) === key),
    )?.entity.key;
  }
  return undefined;
}
