import { match } from 'ts-pattern';
import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { fixtureGraph } from '../testing/live';
import type { JumpItem } from './jumpMatch';
import { JUMP_LIMIT, jumpResults } from './jumpMatch';

const self = fixtureGraph('self');
const redis = fixtureGraph('redis');

const label = (item: JumpItem): string =>
  match(item)
    .with({ type: 'entity' }, ({ key }) => key)
    .with({ type: 'file' }, ({ path }) => `file:${path}`)
    .with({ type: 'rule' }, ({ rule }) => `rule:${rule}`)
    .exhaustive();
const labels = (graph: typeof self, query: string) => jumpResults(graph, query).map(label);

describe('jumpResults', () => {
  it('lists entities in outline order for an empty query, up to the limit', () => {
    const all = self.all.map((d) => keyOf(d.entity.key));
    expect(labels(self, '  ')).toEqual(all.slice(0, JUMP_LIMIT));
  });

  it('puts an exact title or id first, whatever the case or separator', () => {
    expect(labels(self, 'run check')[0]).toBe('operation.run_check');
    expect(labels(self, 'RUN_CHECK')[0]).toBe('operation.run_check');
    expect(labels(redis, 'bgsave')[0]).toBe('operation.bgsave_cmd');
  });

  it('ranks a title prefix above a match inside a word', () => {
    // `flow.check_pipeline` starts with "Check", outranking operations containing "check" mid-title.
    const hits = labels(self, 'check');
    expect(hits[0]).toBe('flow.check_pipeline');
    expect(hits).toContain('operation.run_check');
    expect(hits.indexOf('flow.check_pipeline')).toBeLessThan(hits.indexOf('operation.run_check'));
  });

  it('finds operations and states by their owner, after the entities it names', () => {
    const hits = labels(redis, 'rdb');
    expect(hits[0]).toBe('component.rdb');
    expect(hits).toContain('operation.bgsave_cmd');
    expect(hits).not.toContain('operation.exec_cmd');
  });

  it('finds reminders by category and ID', () => {
    expect(labels(self, 'pin/needs')).toEqual(['rule:pin/needs-update']);
    expect(labels(self, 'rerun required')).toEqual(['rule:verify/rerun-required']);
  });

  it('lists a whole kind when the query names it', () => {
    const operations = self.byKind('operation').map((d) => keyOf(d.entity.key));
    expect(labels(self, 'operation').filter((k) => k.startsWith('operation.'))).toEqual(
      operations.slice(0, JUMP_LIMIT),
    );
  });
  it('matches rule codes after entities', () => {
    const results = labels(self, 'forbidden');
    expect(results).toContain('rule:arch/forbidden-dep');
    const firstRule = results.findIndex((r) => r.startsWith('rule:'));
    expect(results.slice(firstRule).filter((r) => !r.startsWith('rule:'))).toEqual([]);
  });

  it('switches to files on a leading slash: the typed path first, then known spec and source files', () => {
    expect(labels(self, '/crates/ael-engine/src/session/mod.rs')).toEqual([
      'file:crates/ael-engine/src/session/mod.rs',
    ]);
    expect(
      jumpResults(self, '/crates/ael-engine/src', [
        'crates/ael-engine/src/session/mod.rs',
        'crates/ael-engine/src/history/mod.rs',
      ]).map(label),
    ).toEqual([
      'file:crates/ael-engine/src',
      'file:crates/ael-engine/src/history/mod.rs',
      'file:crates/ael-engine/src/session/mod.rs',
    ]);
    const spec = labels(self, '/engine.k');
    expect(spec[0]).toBe('file:engine.k');
    expect(spec).toContain('file:.ael/engine/engine.k');
    expect(labels(self, '/')).toEqual([]);
  });

  it('returns nothing for a query nothing matches', () => {
    expect(labels(self, 'zzzz qqqq')).toEqual([]);
  });
});
