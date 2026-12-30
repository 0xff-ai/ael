import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { CORE_EDGE_RELS } from '../ael/schema';
import { relationPhrase } from '../document/references';
import { fixtureGraph } from '../testing/live';
import { summarizeFindings } from './FindingsButton';
import { activeVerb, relationGroups } from './relations';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');

describe('relationGroups', () => {
  it('keeps every edge once, grouped by direction and relation', () => {
    for (const graph of [self, redis]) {
      for (const detail of graph.all) {
        const groups = relationGroups(detail);
        for (const group of groups) {
          expect(group.id).toBe(`${group.dir}.${group.rel}`);
          expect(group.verb).toBe(
            group.dir === 'in' ? relationPhrase(group.rel) : activeVerb(group.rel),
          );
        }
        const shown = groups.flatMap((g) => g.refs.map((k) => `${g.id} ${keyOf(k)}`));
        const edges = new Set([
          ...(detail.outgoing ?? []).map((e) => `out.${e.rel} ${keyOf(e.dst)}`),
          ...(detail.incoming ?? []).map((e) => `in.${e.rel} ${keyOf(e.src)}`),
        ]);
        expect(shown.sort()).toEqual(Array.from(edges).sort());
      }
    }
  });

  it('never names a relation the same from both ends', () => {
    for (const rel of CORE_EDGE_RELS) {
      expect(activeVerb(rel), rel).not.toBe(relationPhrase(rel));
    }
    expect(activeVerb('owner')).not.toBe(relationPhrase('owner'));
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

  it('prioritizes errors and lists distinct rules in encounter order', () => {
    expect(summarizeFindings([warning, error, warning])).toEqual({
      tone: 'error',
      rules: [warning.rule, error.rule],
    });
  });
});
