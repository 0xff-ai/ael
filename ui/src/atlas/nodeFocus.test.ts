import { expect, it } from 'vitest';
import { NO_HIGHLIGHT, nodeFocus } from './focus';
import type { AtlasEdge, AtlasRel } from './projection';

const edge = (src: string, rel: AtlasRel, dst: string): AtlasEdge => ({
  id: `${src} ${rel} ${dst}`,
  src,
  dst,
  rel,
  route: true,
});
const edges = [
  edge('a', 'uses', 'b'),
  edge('a', 'forbids', 'b'),
  edge('a', 'forbids', 'c'),
  edge('d', 'forbids', 'a'),
];
const highlight = {
  ...NO_HIGHLIGHT,
  keys: new Set(['a', 'b', 'c', 'd']),
  edges: new Set(edges.map(({ id }) => id)),
};

it('marks what the anchor forbids, and a container it also uses as partial', () => {
  expect(nodeFocus(edges, highlight, 'a')).toEqual({
    litKeys: new Set(['a', 'b', 'c']),
    forbids: new Map([
      ['b', 'partial'],
      ['c', 'forbidden'],
    ]),
  });
});

it('marks every lit forbidden end without an anchor, and nothing without a highlight', () => {
  const { litKeys, forbids } = nodeFocus(edges, highlight, undefined);
  expect(litKeys).toEqual(highlight.keys);
  expect([...forbids.keys()]).toEqual(['b', 'c', 'a']);
  expect(nodeFocus(edges, NO_HIGHLIGHT, 'a')).toEqual({ litKeys: new Set(), forbids: new Map() });
});
