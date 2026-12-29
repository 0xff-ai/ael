import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { entitiesOf, orderDocument } from './order';

// `ael/properties.test.ts` fuzzes the placement, the path to every entity and the component
// nesting on synthetic graphs; these hold layer order to what the fixtures exercise.
const graphs = WORKSPACES.map((ws) => [ws, fixtureGraph(ws)] as const);

const keys = (sections: ReturnType<typeof orderDocument>): string[] =>
  entitiesOf(sections).map((d) => keyOf(d.entity.key));

describe('orderDocument', () => {
  describe.each(graphs)('%s', (_, graph) => {
    it('layer order is layer › kind, entities in graph order', () => {
      expect(keys(orderDocument(graph, 'layer'))).toEqual(
        graph.all.map((d) => keyOf(d.entity.key)),
      );
      for (const layer of orderDocument(graph, 'layer')) {
        expect(layer.items).toEqual([]);
        for (const kind of layer.sections) {
          expect(kind.items.filter((d) => d.entity.key.kind !== kind.kind)).toEqual([]);
        }
      }
    });
  });
});
