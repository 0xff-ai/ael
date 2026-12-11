import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { entitiesOf, ORDERS, orderDocument } from '../reading/order';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { type ExplorerNode, explorerKeys, explorerTree, openFor } from './explorerTree';

/** Every entity node whose own key reappears anywhere beneath it. */
function selfChildren(nodes: readonly ExplorerNode[]): string[] {
  return nodes.flatMap((n) => [
    ...(n.type === 'entity' && explorerKeys(n.children).includes(n.key) ? [n.key] : []),
    ...selfChildren(n.children),
  ]);
}

describe('explorerTree', () => {
  describe.each(WORKSPACES)('%s', (ws) => {
    const graph = fixtureGraph(ws);
    it.each(ORDERS)(
      'by %s: places every entity once in document order with no self-children',
      (order) => {
        const sections = orderDocument(graph, order);
        const tree = explorerTree(sections);
        const keys = explorerKeys(tree);
        expect(new Set(keys).size).toBe(keys.length);
        expect(keys).toEqual(entitiesOf(sections).map((d) => keyOf(d.entity.key)));
        expect(keys).toHaveLength(graph.all.length);
        expect(selfChildren(tree)).toEqual([]);
      },
    );
  });

  it('makes a component its own row, with what it hosts beneath (self, by component)', () => {
    const tree = explorerTree(orderDocument(fixtureGraph('self'), 'component'));
    const findEntity = (nodes: readonly ExplorerNode[], key: string): ExplorerNode | undefined => {
      for (const n of nodes) {
        if (n.type === 'entity' && n.key === key) return n;
        const hit = findEntity(n.children, key);
        if (hit !== undefined) return hit;
      }
      return undefined;
    };
    const cli = findEntity(tree, 'component.ael_cli');
    expect(cli?.type).toBe('entity');
    const children = explorerKeys(cli?.children ?? []);
    expect(children.length).toBeGreaterThan(0);
    expect(children).not.toContain('component.ael_cli');
    // Hosted rows are the component's interfaces, states, operations and configs.
    for (const key of children) expect(key).toMatch(/^(interface|state|operation|config)\./);
  });

  it('opens the path to an entity, and a component itself when it is current', () => {
    const tree = explorerTree(orderDocument(fixtureGraph('self'), 'component'));
    expect(openFor(tree, 'operation.ael_engine::run_check')).toEqual([
      'component.core',
      'component.ael_engine',
    ]);
    expect(openFor(tree, 'component.ael_engine')).toEqual([
      'component.core',
      'component.ael_engine',
    ]);
    expect(openFor(tree, 'nope.nope')).toEqual([]);
    const byFacet = explorerTree(orderDocument(fixtureGraph('self'), 'layer'));
    // A facet folds; its kind headings do not.
    expect(openFor(byFacet, 'operation.ael_engine::run_check')).toEqual(['layer.behavior']);
  });
});
