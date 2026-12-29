import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { CORE_EDGE_RELS } from '../ael/schema';
import { relationPhrase } from '../document/references';
import { fixtureGraph } from '../testing/live';
import { summarizeFindings } from './FindingsButton';
import { activeVerb, relationGroups } from './relations';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');

const detail = (graph: typeof self, key: string) => {
  const d = graph.get(key);
  if (d === undefined) throw new Error(key);
  return d;
};

describe('relationGroups', () => {
  it('groups each direction by relation, over the entities on the other end', () => {
    for (const graph of [self, redis]) {
      for (const d of graph.all) {
        for (const g of relationGroups(d)) {
          const others =
            g.dir === 'out'
              ? (d.outgoing ?? []).filter((e) => e.rel === g.rel).map((e) => e.dst)
              : (d.incoming ?? []).filter((e) => e.rel === g.rel).map((e) => e.src);
          expect(g.id).toBe(`${g.dir}.${g.rel}`);
          expect(new Set(g.refs.map(keyOf))).toEqual(new Set(others.map(keyOf)));
        }
      }
    }
  });

  it('shows the owner edge from both sides', () => {
    for (const key of ['operation.bgsave_cmd', 'state.rdb_child']) {
      const owner = relationGroups(detail(redis, key)).find((g) => g.id === 'out.owner');
      expect(owner?.refs.map(keyOf)).toEqual(['component.rdb']);
      const owned = relationGroups(detail(redis, 'component.rdb')).find((g) => g.id === 'in.owner');
      expect(owned?.refs.map(keyOf)).toContain(key);
    }
  });

  it('never names a relation the same from both ends', () => {
    for (const rel of CORE_EDGE_RELS) expect(activeVerb(rel), rel).not.toBe(relationPhrase(rel));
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
});

describe('summarizeFindings', () => {
  const warning = {
    entity: null,
    loc: null,
    message: '',
    rule: 'bind/unbound-file',
    severity: 'warning',
  } as const;
  const error = { ...warning, rule: 'bind/broken-anchor', severity: 'error' } as const;

  it('omits empty findings', () => {
    expect(summarizeFindings([])).toBeUndefined();
  });

  it.each([warning, error])('takes the tone of a single $severity', (finding) => {
    expect(summarizeFindings([finding])).toEqual({ tone: finding.severity, rules: [finding.rule] });
  });

  it('names a repeated rule once', () => {
    expect(summarizeFindings([warning, warning])?.rules).toEqual([warning.rule]);
  });

  it('prioritizes errors and lists distinct rules in encounter order', () => {
    expect(summarizeFindings([warning, error, warning])).toEqual({
      tone: 'error',
      rules: [warning.rule, error.rule],
    });
  });
});
