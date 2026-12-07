import { describe, expect, it } from 'vitest';
import { type EntityKey, keyOf } from '../ael/keys';
import { bodyOf, ContextEnvelope, type OperationFootprint } from '../ael/schema';
import { fixture, fixtureGraph, WORKSPACES } from '../testing/live';
import { layoutBlastRadius } from './BlastRadius.layout';
import type { Label } from './geometry';
import { labelOverlaps, MEASURERS, outOfBounds, strokeCrossings, tally } from './testing';

const contexts = [
  'redis/context/operation.rdb.bgsave_cmd.json',
  'self/context/operation.ael_engine.run_check.json',
  'self/context/component.ael_engine.json',
  'self/context/state.ael_engine.engine_session.json',
];
const footprints = new Map<string, OperationFootprint>(
  contexts.flatMap((path) =>
    (fixture(path, ContextEnvelope).operation_footprints ?? []).map(
      (f) => [`${path.split('/')[0]} ${keyOf(f.operation)}`, f] as const,
    ),
  ),
);

const cases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('operation').flatMap((d) => {
    const body = bodyOf(d.entity.body);
    if (body.kind !== 'operation') return [];
    const name = `${ws} ${keyOf(d.entity.key)}`;
    const base = { key: d.entity.key, spec: body.spec, graph };
    const footprint = footprints.get(name);
    return [
      { name, ...base, footprint: undefined },
      ...(footprint === undefined ? [] : [{ name: `${name} + footprint`, ...base, footprint }]),
    ];
  });
});

const keys = (ls: readonly Label[]) =>
  tally(ls.flatMap((l) => (l.content.kind === 'ref' ? [keyOf(l.content.key)] : [])));
const stamps = (ls: readonly Label[], tone: string) =>
  tally(
    ls.flatMap((l) =>
      l.content.kind === 'stamp' && l.content.tone === tone ? [l.content.text] : [],
    ),
  );
const minus = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) =>
  a.filter((x) => !b.some((y) => keyOf(y) === keyOf(x)));
const union = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) => [
  ...a,
  ...minus(b, a),
];

describe('layoutBlastRadius', () => {
  it('tests footprints from context fixtures, with transitive extras', () => {
    expect(cases.filter((c) => c.footprint !== undefined).map((c) => c.name)).toEqual(
      expect.arrayContaining([
        'self operation.ael_engine::run_check + footprint',
        'redis operation.rdb::bgsave_cmd + footprint',
      ]),
    );
  });

  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      for (const c of cases) {
        describe(c.name, () => {
          const g = layoutBlastRadius(c, measure);
          const s = g.sections;

          it('no two label boxes overlap and no stroke crosses one', () => {
            expect(labelOverlaps(g)).toEqual([]);
            expect(strokeCrossings(g)).toEqual([]);
            expect(outOfBounds(g)).toEqual([]);
          });

          it('shows every read, write, effect and call of the body exactly once', () => {
            expect(keys(s.reads)).toEqual(tally((c.spec.reads ?? []).map(keyOf)));
            expect(keys(s.writes)).toEqual(tally((c.spec.writes ?? []).map(keyOf)));
            expect(stamps(s.effects, 'direct')).toEqual(tally(c.spec.effects?.has ?? []));
            expect(stamps(s.effects, 'forbidden')).toEqual(tally(c.spec.effects?.forbids ?? []));
            expect(keys(s.calls)).toEqual(
              tally(union(c.spec.calls, c.footprint?.transitive_calls).map(keyOf)),
            );
            for (const l of Object.values(s).flat()) {
              expect(g.labels.filter((x) => x === l)).toHaveLength(1);
            }
          });

          it('captions a side only when it has refs', () => {
            const captions = g.labels.flatMap((l) =>
              l.content.kind === 'text' && l.content.role === 'caps' ? l.content.lines : [],
            );
            expect(captions.includes('Reads')).toBe((c.spec.reads ?? []).length > 0);
            expect(captions.includes('Writes')).toBe((c.spec.writes ?? []).length > 0);
          });

          it('puts reads left of the plate and writes right of it', () => {
            for (const l of s.reads) expect(l.box.x + l.box.w).toBeLessThan(g.plate.x);
            for (const l of s.writes) expect(l.box.x).toBeGreaterThan(g.plate.x + g.plate.w);
          });

          it('adds only what the footprint reaches beyond the body, once', () => {
            const f = c.footprint;
            expect(keys(s.viaReads)).toEqual(
              tally(minus(f?.transitive_reads, c.spec.reads).map(keyOf)),
            );
            expect(keys(s.viaWrites)).toEqual(
              tally(minus(f?.transitive_writes, c.spec.writes).map(keyOf)),
            );
            const direct = c.spec.effects?.has ?? [];
            expect(stamps(s.viaEffects, 'inherited')).toEqual(
              tally((f?.transitive_effects ?? []).filter((e) => !direct.includes(e))),
            );
          });
        });
      }
    });
  }
});
