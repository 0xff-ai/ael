import { describe, expect, it } from 'vitest';
import { fixture } from '../testing/live';
import { buildGraph } from './graph';
import { compareCodeUnits, KIND_ORDER, keyOf } from './keys';
import { GraphReport, MapReport } from './schema';

const self = buildGraph(fixture('self/graph.json', GraphReport));
const redis = buildGraph(fixture('redis/graph.json', GraphReport));

describe('buildGraph', () => {
  it('orders every entity by kind order, then id', () => {
    const map = fixture('self/map.json', MapReport);
    expect(map.total_entities).toBeGreaterThan(0);
    expect(self.all).toHaveLength(map.total_entities);
    const order = self.all.map(
      (d) => [KIND_ORDER.indexOf(d.entity.key.kind), d.entity.key.id] as const,
    );
    const sorted = order.toSorted(
      ([kindA, idA], [kindB, idB]) => kindA - kindB || compareCodeUnits(idA, idB),
    );
    expect(order).toEqual(sorted);
    const total = KIND_ORDER.reduce((count, kind) => count + self.byKind(kind).length, 0);
    expect(total).toBe(self.all.length);
  });

  it('finds an entity by key object or canonical string', () => {
    const byString = self.get('operation.run_check');
    expect(byString?.entity.key).toEqual({ kind: 'operation', id: 'run_check' });
    expect(self.get({ kind: 'operation', id: 'run_check' })).toBe(byString);
    expect(self.get('operation.nope')).toBeUndefined();
  });

  it('filters engine edges by relation', () => {
    const all = self.outgoing('operation.run_check');
    const reads = self.outgoing('operation.run_check', 'reads');
    expect(reads.length).toBeGreaterThan(0);
    expect(reads).toEqual(all.filter((e) => e.rel === 'reads'));
    const targets = self.incoming('state.engine_session').map((edge) => keyOf(edge.dst));
    expect(new Set(targets)).toEqual(new Set(['state.engine_session']));
  });

  it('lists child components through `parent` edges', () => {
    const parents = redis
      .byKind('component')
      .filter((d) => redis.children(d.entity.key).length > 0);
    expect(parents.length).toBeGreaterThan(0);
    for (const parent of parents) {
      for (const child of redis.children(parent.entity.key)) {
        const spec = 'Component' in child.entity.body ? child.entity.body.Component : undefined;
        expect(spec?.parent).toEqual(parent.entity.key);
      }
    }
    expect(redis.children({ kind: 'component', id: 'no_such' })).toEqual([]);
  });
});
