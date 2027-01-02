import { describe, expect, it } from 'vitest';
import { isExternal } from '../ael/body';
import { byDeclaration } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { entitiesOf, holdersOf, orderDocument } from './order';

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

    it('component order is intent, components as declared with what is external last, then the rest', () => {
      const sections = orderDocument(graph, 'component');
      const group = ({ lead, layer }: (typeof sections)[number]): number => {
        if (lead === undefined) {
          return layer === 'intent' ? 0 : 3;
        }
        return isExternal(lead.entity.body) ? 2 : 1;
      };
      const groups = sections.map(group);
      expect(groups).toEqual(groups.toSorted());
      for (const kind of [1, 2]) {
        const leads = sections.flatMap((s) => (group(s) === kind ? (s.lead ?? []) : []));
        expect(leads).toEqual(leads.toSorted(byDeclaration));
      }
    });
  });
});

describe('holdersOf', () => {
  it('leads from a root component down to the one that holds the entity', () => {
    const graph = fixtureGraph('self');
    expect(holdersOf(graph, 'operation.compile_bundle').map(keyOf).at(-1)).toBe(
      keyOf(
        graph.outgoing('operation.compile_bundle', 'owner')[0]?.dst ?? {
          kind: 'component',
          id: '',
        },
      ),
    );
    for (const detail of graph.byKind('component')) {
      const { key } = detail.entity;
      const holders = holdersOf(graph, keyOf(key));
      // Each holder is the parent of the next, and the last of the component itself.
      const chain = [...holders, key];
      expect(graph.outgoing(chain[0] ?? key, 'parent')).toEqual([]);
      for (const [i, holder] of holders.entries()) {
        const held = chain[i + 1] ?? key;
        expect(graph.outgoing(held, 'parent').map(({ dst }) => dst)).toEqual([holder]);
      }
    }
  });

  it('is empty for what belongs to no component', () => {
    const graph = fixtureGraph('self');
    for (const detail of graph.byKind('requirement')) {
      expect(holdersOf(graph, keyOf(detail.entity.key))).toEqual([]);
    }
  });
});
