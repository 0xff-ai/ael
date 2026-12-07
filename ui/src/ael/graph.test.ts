import { describe, expect, it } from 'vitest';
import { fixture } from '../testing/live';
import { buildGraph } from './graph';
import { KIND_ORDER, keyOf } from './keys';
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
    const sorted = [...order].sort(
      ([ka, ia], [kb, ib]) => ka - kb || (ia < ib ? -1 : ia > ib ? 1 : 0),
    );
    expect(order).toEqual(sorted);
  });

  it('finds an entity by key object or canonical string', () => {
    const byString = self.get('operation.ael_engine::run_check');
    expect(byString?.entity.key).toEqual({ kind: 'operation', id: 'ael_engine::run_check' });
    expect(self.get({ kind: 'operation', id: 'ael_engine::run_check' })).toBe(byString);
    expect(self.get('operation.nope')).toBeUndefined();
  });

  it('groups by kind and covers every entity once', () => {
    const total = KIND_ORDER.reduce((n, k) => n + self.byKind(k).length, 0);
    expect(total).toBe(self.all.length);
    expect(self.byKind('operation').every((d) => d.entity.key.kind === 'operation')).toBe(true);
  });

  it('filters engine edges by relation', () => {
    const all = self.outgoing('operation.ael_engine::run_check');
    const reads = self.outgoing('operation.ael_engine::run_check', 'reads');
    expect(reads.length).toBeGreaterThan(0);
    expect(reads).toEqual(all.filter((e) => e.rel === 'reads'));
    for (const e of self.incoming('state.ael_engine::engine_session')) {
      expect(keyOf(e.dst)).toBe('state.ael_engine::engine_session');
    }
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
