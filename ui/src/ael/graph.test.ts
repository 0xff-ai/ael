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
    const total = KIND_ORDER.reduce((n, k) => n + self.byKind(k).length, 0);
    expect(total).toBe(self.all.length);
  });

  it('finds an entity by key object or canonical string', () => {
    const byString = self.get('operation.ael_engine::run_check');
    expect(byString?.entity.key).toEqual({ kind: 'operation', id: 'ael_engine::run_check' });
    expect(self.get({ kind: 'operation', id: 'ael_engine::run_check' })).toBe(byString);
    expect(self.get('operation.nope')).toBeUndefined();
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

  it('exposes effective KCL pack schemas narrowed by `.ael/ext`', () => {
    const schema = self.packSchema('ext.WorkItem', 'work.Item');
    expect(schema).toBeDefined();
    expect(schema?.['x-ael-base-schema']).toBe('work.Item');
    const properties = schema?.properties as Record<string, Record<string, unknown>>;
    expect(properties.status?.enum).toEqual([
      'proposed',
      'ready',
      'in_progress',
      'blocked',
      'deferred',
      'done',
    ]);
    expect(properties.priority?.enum).toEqual(['p0', 'p1', 'p2', 'p3']);
    expect(properties.area?.enum).toHaveLength(8);
    // The base pack schema remains addressable for columns the extension does not narrow.
    expect(self.packSchema('work.Item')).toBeDefined();
    expect(self.packSchema('nope.Item')).toBeUndefined();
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
