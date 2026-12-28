import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { fixtureGraph } from '../testing/live';
import { summarizeFindings } from './FindingsButton';
import { relationGroups } from './relations';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');

const detail = (graph: typeof self, key: string) => {
  const d = graph.get(key);
  if (d === undefined) throw new Error(key);
  return d;
};

describe('relationGroups', () => {
  it('reads outgoing edges with active verbs and incoming ones with passive phrases', () => {
    const verbs = relationGroups(detail(redis, 'operation.rdb::bgsave_cmd')).map(
      (g) => `${g.dir}:${g.verb}:${g.refs.length}`,
    );
    expect(verbs).toContain('out:reads:2');
    expect(verbs).toContain('out:writes:1');
    expect(verbs).toContain('out:satisfies:1');
    expect(verbs).toContain('in:affected by:1');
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

  it.each([
    [warning, 'unbound file'],
    [error, 'broken anchor'],
  ] as const)('names a single $severity by rule', (finding, text) => {
    expect(summarizeFindings([finding])).toEqual({
      tone: finding.severity,
      label: `${finding.severity}s: ${text}`,
      text,
    });
  });

  it('keeps a repeated rule singular', () => {
    expect(summarizeFindings([warning, warning])?.text).toBe('unbound file');
  });

  it('prioritizes errors and lists distinct rules in encounter order', () => {
    expect(summarizeFindings([warning, error, warning])).toEqual({
      tone: 'error',
      label: 'errors: unbound file, broken anchor',
      text: 'rules',
    });
  });
});
