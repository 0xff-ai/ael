import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { entitiesOf, ORDERS, orderDocument } from '../reading/order';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import type { ExplorerNode } from './explorerTree';
import { explorerKeys, explorerTree, openFor } from './explorerTree';

/** Every entity node whose own key reappears anywhere beneath it. */
function selfChildren(nodes: readonly ExplorerNode[]): string[] {
  return nodes.flatMap((explorerNode) => [
    ...(explorerNode.type === 'entity' &&
    explorerKeys(explorerNode.children).includes(explorerNode.key)
      ? [explorerNode.key]
      : []),
    ...selfChildren(explorerNode.children),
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

  it('opens the path to an entity, and a component itself when it is current', () => {
    const tree = explorerTree(orderDocument(fixtureGraph('self'), 'component'));
    expect(openFor(tree, 'operation.run_check')).toEqual([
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
    expect(openFor(byFacet, 'operation.run_check')).toEqual(['layer.behavior']);
  });
});
