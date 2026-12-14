import { describe, expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { GraphReport } from '../ael/schema';
import { fixture } from '../testing/live';
import { footprintAxis, footprintOnAxis, placesOf } from './footprint';
import { linkedTo, packsOf } from './model';
import { blastRadius, membersOf, placeRows } from './placement';
import {
  comparator,
  defaultOrder,
  facetOf,
  facetValues,
  filterRows,
  formatQuery,
  groupFields,
  groupRows,
  parseQuery,
  withFacet,
} from './query';

// A hand-built workspace with a pack neither `work` nor `security`: its field names (`severity`,
// `phase`, `covers`, `rollout`) appear in no other pack, so anything read from it was read from
// the envelope, not from a pack's name.
const K = (kind: EntityKey['kind'], id: string): EntityKey => ({ kind, id });
const edge = (src: EntityKey, rel: string, dst: EntityKey) => ({ src, rel, dst });
const engine = K('component', 'engine');
const store = K('component', 'store');
const cache = K('component', 'cache');
const run = K('operation', 'engine::run');
const api = K('interface', 'api');
const fresh = K('invariant', 'fresh');
const edges = [
  edge(cache, 'parent', store),
  edge(run, 'component', engine),
  edge(store, 'implements', api),
  edge(fresh, 'scope', cache),
  edge(fresh, 'motivated_by', engine),
];
const entity = (key: EntityKey) => ({
  entity: { key, loc: { file: '.ael/x.k', line: 1 }, body: {} },
  outgoing: edges.filter((e) => e.src === key),
  incoming: edges.filter((e) => e.dst === key),
});
const rec = (schema: string, id: string | null, fields: Record<string, unknown>, refs = {}) => ({
  pack: 'slo',
  schema,
  base_schema: schema.replace('ext.', 'slo.'),
  id,
  fields: { ...(id === null ? {} : { id }), ...fields },
  refs,
  loc: { file: '.ael/slo.k', line: 3 },
});
const report = {
  matches: [engine, store, cache, run, api, fresh].map(entity),
  pack_records: [
    rec('slo.Rollout', 'q3', { title: 'Q3 rollout' }),
    rec(
      'slo.Objective',
      'latency',
      { title: 'Engine latency', severity: 's1', phase: 'active', rollout: { id: 'q3' } },
      { covers: [run] },
    ),
    rec(
      'ext.Objective',
      'uptime',
      {
        title: 'Store uptime',
        severity: 's0',
        phase: 'draft',
        rollout: { id: 'q3' },
        tags: ['ops'],
      },
      { covers: [api] },
    ),
    rec(
      'slo.Objective',
      'freshness',
      { title: 'Cache freshness', severity: 's2', phase: 'retired', rollout: { id: 'q9' } },
      { covers: [fresh, cache] },
    ),
    rec('slo.Waiver', null, { reason: 'load test' }, { covers: [engine] }),
    rec('slo.Waiver', null, { reason: 'migration' }, { covers: [engine] }),
  ],
  views: [
    {
      name: 'slo.live',
      description: 'Objectives in force',
      records: [{ base_schema: 'slo.Objective', schema: 'slo.Objective', id: 'latency' }],
    },
  ],
};
const graph = buildGraph(report as unknown as GraphReport);
const packs = packsOf(graph);
const slo = packs.get('slo');
if (slo === undefined) throw new Error('no slo pack');
const row = (id: string) => slo.rows.find((r) => r.id === id && r.named);

describe('packsOf on a pack it has never heard of', () => {
  it('finds the pack, its schemas most-used first, and every record', () => {
    expect(packs.list.map((p) => p.id)).toEqual(['slo']);
    expect(slo.rows).toHaveLength(6);
    expect(slo.schemas[0]).toBe('slo.Objective');
    expect(slo.schemas).toContain('ext.Objective');
  });

  it('infers lifecycle and rank from value shapes, not pack names', () => {
    expect(slo.lifecycle).toBe('phase');
    expect(slo.rank).toBe('severity');
    expect(row('latency')?.phase).toBe('progress');
    expect(row('uptime')?.phase).toBe('proposed');
    expect(row('freshness')?.phase).toBe('other');
    const severity = slo.fields.find((f) => f.name === 'severity');
    expect(severity?.values).toEqual(['s0', 's1', 's2']);
  });

  it('resolves record links within the pack by id and keeps a dangling one visible', () => {
    expect(row('latency')?.links).toEqual([{ field: 'rollout', rows: ['slo:q3'] }]);
    expect(row('freshness')?.links).toEqual([{ field: 'rollout', rows: ['?q9'] }]);
    expect(slo.group).toBe('rollout');
  });

  it('gives id-less records distinct keys named by their target', () => {
    const waivers = slo.rows.filter((r) => r.schema === 'slo.Waiver');
    expect(waivers.map((w) => w.id)).toEqual(['engine', 'engine']);
    expect(new Set(waivers.map((w) => w.key)).size).toBe(2);
    expect(waivers.map((w) => [w.named, w.title])).toEqual([
      [false, 'Waiver engine'],
      [false, 'Waiver engine'],
    ]);
  });

  it('indexes every ref field, whatever it is called', () => {
    expect(packs.rowsFor('operation.engine::run').map((r) => r.id)).toEqual(['latency']);
    expect(packs.rowsFor('component.cache').map((r) => r.id)).toEqual(['freshness']);
  });

  it('links a component to records on what it owns, naming the owned entity', () => {
    const linked = linkedTo(packs, graph, 'component.engine');
    expect(linked.map((l) => [l.row.id, l.via])).toEqual([
      ['engine', undefined],
      ['engine', undefined],
      ['latency', 'operation.engine::run'],
    ]);
    expect(linkedTo(packs, graph, 'operation.engine::run').map((l) => l.row.id)).toEqual([
      'latency',
    ]);
  });

  it('matches view records to rows by schema and id', () => {
    expect(slo.views).toHaveLength(1);
    expect([...(slo.views[0]?.rows ?? [])]).toEqual(['slo:latency']);
  });
});

describe('footprints', () => {
  it('places an operation inside its owner, an interface on its implementors', () => {
    expect([...placesOf(graph, 'operation.engine::run')]).toEqual([['component.engine', 'inner']]);
    expect([...placesOf(graph, 'interface.api')]).toEqual([['component.store', 'soft']]);
  });

  it('places other kinds through their edges, but not through motivations', () => {
    expect([...placesOf(graph, 'invariant.fresh')]).toEqual([['component.cache', 'soft']]);
  });

  it('keeps the strongest reach per component and rolls nested ones up to the axis', () => {
    const fp = row('freshness')?.footprint;
    expect(fp?.get('component.cache')).toBe('direct');
    const fps = slo.rows.map((r) => r.footprint);
    expect(footprintAxis(graph, fps)).toEqual([
      'component.cache',
      'component.engine',
      'component.store',
    ]);
    const tight = footprintAxis(graph, fps, 2);
    expect(tight).toEqual(['component.engine', 'component.store']);
    expect([...footprintOnAxis(graph, new Set(tight), fp ?? new Map())]).toEqual([
      ['component.store', 'inner'],
    ]);
    expect(packs.rowsOn('component.store').map(({ row: r }) => r.id)).toEqual(['uptime']);
  });
});

describe('map placement', () => {
  // The system level: the operation rolls into its component, the nested cache into the store.
  const standsFor = new Map([
    ['component.engine', 'component.engine'],
    ['operation.engine::run', 'component.engine'],
    ['component.store', 'component.store'],
    ['component.cache', 'component.store'],
  ]);
  const placed = placeRows(graph, slo.rows, standsFor);
  const on = (node: string) =>
    (placed.get(node) ?? []).map((p) => [p.row.id, p.member ?? null]).sort();

  it('puts a record on the node it names, and a rolled-up entity as the node’s member', () => {
    expect(on('component.engine')).toEqual([
      ['engine', null],
      ['engine', null],
      ['latency', 'operation.engine::run'],
    ]);
  });

  it('places what is not drawn (an interface, an invariant) through its footprint, once', () => {
    expect(on('component.store')).toEqual([
      ['freshness', null],
      ['uptime', null],
    ]);
  });

  it('lists member rows per node and a group’s blast radius', () => {
    expect([...membersOf(placed)]).toEqual([['component.engine', ['operation.engine::run']]]);
    const q3 = new Set(
      slo.rows.filter((r) => r.links.some((l) => l.rows.includes('slo:q3'))).map((r) => r.key),
    );
    expect([...blastRadius(placed, q3)].sort()).toEqual(['component.engine', 'component.store']);
  });
});

describe('queries', () => {
  it('parses fields, alternatives, negation and quoted text', () => {
    expect(parseQuery('phase=active,draft severity!=s2 "engine lat" -waiver')).toEqual([
      { type: 'field', field: 'phase', values: ['active', 'draft'], negate: false },
      { type: 'field', field: 'severity', values: ['s2'], negate: true },
      { type: 'text', text: 'engine lat', negate: false },
      { type: 'text', text: 'waiver', negate: true },
    ]);
    expect(formatQuery(parseQuery('a=b "x y"'))).toBe('a=b "x y"');
  });

  it('filters on enum, link, list and ref fields, a ref by its bare id', () => {
    const ids = (q: string) => filterRows(slo.rows, { query: q }).map((r) => r.id);
    expect(ids('phase=active,draft')).toEqual(['latency', 'uptime']);
    expect(ids('rollout=q3')).toEqual(['latency', 'uptime']);
    expect(ids('tags=ops')).toEqual(['uptime']);
    expect(ids('covers=engine::run')).toEqual(['latency']);
    expect(ids('covers=engine')).toEqual(['engine', 'engine']);
    expect(ids('severity!=s0 objective')).toEqual(['latency', 'freshness']);
    expect(ids('latency')).toEqual(['latency']);
  });

  it('narrows to a view preset before the query', () => {
    const view = slo.views[0]?.rows;
    expect(filterRows(slo.rows, { query: '', view }).map((r) => r.id)).toEqual(['latency']);
  });

  it('sets and reads a facet without touching other terms', () => {
    const q = withFacet('text severity!=s2', 'phase', ['active']);
    expect(q).toBe('text severity!=s2 phase=active');
    expect(facetOf(q, 'phase')).toEqual(['active']);
    expect(withFacet(q, 'phase', [])).toBe('text severity!=s2');
  });

  it('sorts rank numerically, lifecycle by phase, and missing values last', () => {
    const objectives = slo.rows.filter((r) => r.base === 'slo.Objective');
    const by = (field: string) => [...objectives].sort(comparator(slo, field)).map((r) => r.id);
    expect(by('severity')).toEqual(['uptime', 'latency', 'freshness']);
    expect(by('phase')).toEqual(['latency', 'uptime', 'freshness']);
    const all = [...slo.rows].sort(comparator(slo, 'severity')).map((r) => r.id);
    expect(all.slice(-3)).toEqual(['q3', 'engine', 'engine']);
    expect([...slo.rows].sort(defaultOrder(slo))[0]?.id).toBe('latency');
    expect(facetValues(slo, 'rollout')).toEqual(['?q9', 'q3']);
  });
});

describe('grouping', () => {
  it('groups by a record link in the linked records’ order, the unlinked last', () => {
    const groups = groupRows(slo, slo.rows, 'rollout');
    expect(groups.map((g) => g.value)).toEqual(['slo:q3', '?q9', undefined]);
    expect(groups[0]?.rows.map((r) => r.id)).toEqual(['latency', 'uptime']);
  });

  it('keeps the reader’s order inside a group and the enum’s order across groups', () => {
    const objectives = slo.rows.filter((r) => r.base === 'slo.Objective');
    const reversed = [...objectives].reverse();
    const groups = groupRows(slo, reversed, 'severity');
    expect(groups.map((g) => g.value)).toEqual(['s0', 's1', 's2']);
    const byPhase = groupRows(slo, reversed, 'phase');
    expect(byPhase.map((g) => g.value)).toEqual(['active', 'draft', 'retired']);
  });

  it('offers enums, links, references and (with several) the schema', () => {
    expect(groupFields(slo)).toEqual(
      expect.arrayContaining(['severity', 'phase', 'rollout', 'covers', 'schema']),
    );
    expect(groupFields(slo)).not.toContain('tags');
  });
});

describe('packsOf on this repository', () => {
  const self = buildGraph(fixture('self/graph.json', GraphReport));
  const real = packsOf(self);

  it('reads each pack in the workspace, and every record into exactly one row', () => {
    expect(real.list.flatMap((p) => p.rows)).toHaveLength(self.packRecords.length);
    const keys = real.list.flatMap((p) => p.rows.map((r) => r.key));
    expect(new Set(keys).size).toBe(keys.length);
  });

  it('agrees with the engine’s reverse index on every referenced entity', () => {
    for (const d of self.all) {
      const key = `${d.entity.key.kind}.${d.entity.key.id}`;
      expect(real.rowsFor(key).length).toBe(new Set(self.packRecordsFor(key)).size);
    }
  });

  it('places every record that names an entity the graph knows', () => {
    for (const r of real.list.flatMap((p) => p.rows)) {
      const known = r.refs.flatMap((f) => f.keys).some((k) => self.get(k) !== undefined);
      if (known) expect(r.footprint.size).toBeGreaterThan(0);
    }
  });
});

describe('effective KCL pack_schemas integration', () => {
  const schemaGraph = buildGraph({
    view: 'query',
    query: '',
    matches: [entity(engine)],
    pack_records: [
      {
        pack: 'work',
        schema: 'ext.WorkItem',
        base_schema: 'work.Item',
        id: 'fix_anchor',
        refs: { targets: [engine] },
        fields: {
          id: 'fix_anchor',
          title: 'Fix anchor',
          statement: 'Fix anchor attribution.',
          kind: 'bug',
          priority: 'p0',
          status: 'ready',
          targets: [engine],
        },
      },
    ],
    reverse_pack_refs: { 'component.engine': [0] },
    pack_schemas: {
      'ext.WorkItem': {
        $schema: 'https://json-schema.org/draft/2020-12/schema',
        type: 'object',
        'x-ael-kcl-schema': 'ext.WorkItem',
        'x-ael-base-schema': 'work.Item',
        'x-ael-pack': 'work',
        'x-ael-field-order': [
          'id',
          'title',
          'statement',
          'kind',
          'priority',
          'status',
          'milestone',
          'targets',
          'area',
          'blocked_reason',
        ],
        properties: {
          id: { type: 'string' },
          title: { type: 'string' },
          statement: { type: 'string' },
          kind: {
            $ref: '#/$defs/AelWorkKind',
            description: 'Work item class.',
          },
          priority: {
            type: 'string',
            enum: ['p0', 'p1', 'p2', 'p3'],
            description: 'Priority tier.',
          },
          status: {
            type: 'string',
            enum: ['proposed', 'ready', 'in_progress', 'blocked', 'deferred', 'done'],
            description: 'Current lifecycle state.',
          },
          milestone: {
            $ref: '#/$defs/MilestoneRef',
            'x-ael-ref': true,
            'x-ael-ref-kind': 'milestone',
            description: 'Target milestone.',
          },
          targets: {
            type: 'array',
            items: { $ref: '#/$defs/Ref' },
            description: 'Referenced architectural entities.',
          },
          area: {
            $ref: '#/$defs/AelWorkArea',
            description: 'Subsystem area.',
          },
          blocked_reason: {
            type: 'string',
            description: 'Why the item is blocked.',
          },
        },
        $defs: {
          AelWorkKind: {
            type: 'string',
            enum: ['bug', 'feature', 'chore', 'research', 'eval'],
          },
          AelWorkArea: {
            type: 'string',
            enum: ['model', 'kcl', 'engine', 'workbench'],
          },
          Ref: {
            type: 'object',
            properties: { kind: { type: 'string' }, id: { type: 'string' } },
          },
          MilestoneRef: {
            type: 'object',
            properties: { id: { type: 'string' } },
          },
        },
      },
    },
  } as unknown as GraphReport);
  const work = packsOf(schemaGraph).get('work');
  if (work === undefined) throw new Error('expected work pack');

  it('surfaces full KCL-declared enum variants even when zero records use them', () => {
    expect(work.lifecycle).toBe('status');
    expect(work.rank).toBe('priority');
    expect(facetValues(work, 'status')).toEqual([
      'in_progress',
      'ready',
      'blocked',
      'proposed',
      'deferred',
      'done',
    ]);
    expect(facetValues(work, 'priority')).toEqual(['p0', 'p1', 'p2', 'p3']);
    expect(facetValues(work, 'kind')).toEqual(['bug', 'feature', 'chore', 'research', 'eval']);
    expect(facetValues(work, 'area')).toEqual(['model', 'kcl', 'engine', 'workbench']);
  });

  it('follows x-ael-field-order, resolves $defs ref/link kinds, and keeps KCL descriptions', () => {
    const names = work.fields.map((f) => f.name);
    // Set fields appear first in KCL declaration order, followed by unset declared fields in order.
    expect(names).toEqual([
      'kind',
      'priority',
      'status',
      'targets',
      'milestone',
      'area',
      'blocked_reason',
    ]);
    expect(work.fields.find((f) => f.name === 'targets')?.type).toBe('ref');
    expect(work.fields.find((f) => f.name === 'milestone')?.type).toBe('link');
    expect(work.fields.find((f) => f.name === 'status')?.description).toBe(
      'Current lifecycle state.',
    );
    expect(work.fields.find((f) => f.name === 'area')?.description).toBe('Subsystem area.');
  });
});
