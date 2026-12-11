import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { CheckReport } from '../ael/schema';
import { fixture, fixtureGraph } from '../testing/live';
import { CONTENTS, chipLine } from './chips';
import { findingsOf, relationGroups } from './relations';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');
const drift = fixture('scenarios/drift/check.json', CheckReport);

const detail = (graph: typeof self, key: string) => {
  const d = graph.get(key);
  if (d === undefined) throw new Error(key);
  return d;
};

describe('relationGroups', () => {
  it('reads outgoing edges with active verbs and incoming ones with passive phrases', () => {
    const groups = relationGroups(detail(redis, 'operation.rdb::bgsave_cmd'));
    const verbs = groups.map((g) => `${g.dir}:${g.verb}:${g.refs.length}`);
    expect(verbs).toContain('out:reads:2');
    expect(verbs).toContain('out:writes:1');
    expect(verbs).toContain('out:satisfies:1');
    expect(verbs).toContain('in:governed by:1');
  });

  it('reads the component edge by kind: operations run in it, states and configs are owned', () => {
    const verbOf = (key: string) =>
      relationGroups(detail(redis, key)).find((g) => g.id === 'out.component')?.verb;
    expect(verbOf('operation.rdb::bgsave_cmd')).toBe('runs in');
    expect(verbOf('state.rdb::rdb_child')).toBe('owned by');
    expect(verbOf('config.aof::appendfsync')).toBe('owned by');
  });

  it('keeps every edge: refs per group sum to the distinct (dir, rel, other) triples', () => {
    for (const graph of [self, redis]) {
      for (const d of graph.all) {
        const triples = new Set([
          ...(d.outgoing ?? []).map((e) => `out ${e.rel} ${keyOf(e.dst)}`),
          ...(d.incoming ?? []).map((e) => `in ${e.rel} ${keyOf(e.src)}`),
        ]);
        const total = relationGroups(d).reduce((n, g) => n + g.refs.length, 0);
        expect(total).toBe(triples.size);
      }
    }
  });

  it('marks the justifying relations as why', () => {
    const groups = relationGroups(detail(self, 'component.ael_engine'));
    const why = groups.filter((g) => g.why).map((g) => g.id);
    expect(why).toEqual(expect.arrayContaining(['out.satisfies', 'out.preserves', 'in.governs']));
    expect(why).not.toContain('out.uses');
  });
});

describe('findingsOf', () => {
  it('returns the check findings on one entity', () => {
    expect(findingsOf(drift, 'operation.rdb::bgsave_cmd').map((d) => d.rule)).toEqual([
      'bind/broken-anchor',
      'bind/broken-anchor',
    ]);
    expect(
      findingsOf(drift, 'operation.command_table::key_write_cmd').map((d) => d.severity),
    ).toEqual(['error']);
    expect(findingsOf(drift, 'component.command_table')).toEqual([]);
  });
});

describe('chipLine', () => {
  const engine = detail(self, 'component.ael_engine');
  const groups = relationGroups(engine);
  const related = new Set(groups.flatMap((g) => g.refs.map(keyOf)));

  it.each(CONTENTS)('%s: every chip is named in words', (content) => {
    const rawEntityKey =
      /\b(requirement|constraint|invariant|measure|component|interface|state|operation|flow|config|decision|tradeoff|assumption)\.[a-z_]+/;
    for (const chip of chipLine(content, engine, self, []).runs.flatMap((r) => r.chips)) {
      expect(chip.label.length).toBeGreaterThan(3);
      expect(chip.label).not.toMatch(rawEntityKey);
    }
  });

  it.each(CONTENTS)('%s: no chip says how many', (content) => {
    const number = /(^|\s)\d+(\s|$)/;
    const bgsave = detail(redis, 'operation.rdb::bgsave_cmd');
    const findings = findingsOf(drift, 'operation.rdb::bgsave_cmd');
    for (const [d, graph, found] of [
      [engine, self, []],
      [bgsave, redis, findings],
    ] as const) {
      for (const chip of chipLine(content, d, graph, found).runs.flatMap((r) => r.chips)) {
        expect(chip.label).not.toMatch(number);
        expect(chip.text ?? '').not.toMatch(number);
      }
    }
  });

  it('kind: one chip per related kind, covering the distinct related entities', () => {
    const chips = chipLine('kind', engine, self, []).runs.flatMap((r) => r.chips);
    expect(new Set(chips.map((c) => c.icon)).size).toBe(chips.length);
    expect(new Set(chips.map((c) => c.icon))).toEqual(
      new Set([...related].map((k) => k.split('.')[0])),
    );
  });

  it('verb: one chip per relation group, pointing the way the relation reads', () => {
    const chips = chipLine('verb', engine, self, []).runs.flatMap((r) => r.chips);
    expect(chips.map((c) => c.target)).toEqual(groups.map((g) => g.id));
    expect(chips.map((c) => c.dir)).toEqual(groups.map((g) => g.dir));
  });

  it('kind: the one way every relation to that kind runs, else both', () => {
    const dirs = chipLine('kind', engine, self, [])
      .runs.flatMap((r) => r.chips)
      .map((chip) => {
        const kind = chip.target.slice('kind.'.length);
        const ways = new Set(
          groups.filter((g) => g.refs.some((k) => k.kind === kind)).map((g) => g.dir),
        );
        expect(chip.dir).toBe(ways.size === 1 ? [...ways][0] : 'both');
        return chip.dir;
      });
    expect(dirs).toContain('both');
  });

  it('names: every name when there are two or fewer, else the first', () => {
    for (const chip of chipLine('names', engine, self, []).runs.flatMap((r) => r.chips)) {
      const n = groups.find((g) => g.id === chip.target)?.refs.length ?? 0;
      expect(chip.names?.length).toBe(n <= 2 ? n : 1);
    }
  });

  it('split: outgoing run, then incoming run', () => {
    const { runs } = chipLine('split', engine, self, []);
    expect(runs.map((r) => r.dir)).toEqual(['out', 'in']);
  });

  it('why: the why groups, then one chip folding every other relation, both ways', () => {
    const chips = chipLine('why', engine, self, []).runs.flatMap((r) => r.chips);
    expect(chips.map((c) => c.target)).toEqual([
      ...groups.filter((g) => g.why).map((g) => g.id),
      'all',
    ]);
    expect(new Set(groups.filter((g) => !g.why).map((g) => g.dir)).size).toBe(2);
    expect(chips.at(-1)?.dir).toBe('both');
  });

  it('puts a state chip first when the entity has findings, named by its rule', () => {
    const bgsave = detail(redis, 'operation.rdb::bgsave_cmd');
    const findings = findingsOf(drift, 'operation.rdb::bgsave_cmd');
    const first = chipLine('verb', bgsave, redis, findings).runs[0]?.chips[0];
    expect(first?.tone).toBe('error');
    expect(first?.text).toBe('broken anchor');
    expect(first?.target).toBe('health');
    expect(first?.dir).toBeUndefined();
  });
});
