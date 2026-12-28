import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { type CodeRef, ContextEnvelope, type Edge } from '../ael/schema';
import { fixture, fixtureGraph } from '../testing/live';
import { affectedBy, codeAnchors, referencedBy, refText } from './references';

it('groups distinct sources per relation and separates decisions', () => {
  const dst = { kind: 'operation', id: 'save' } as const;
  const a = { kind: 'operation', id: 'a' } as const;
  const b = { kind: 'operation', id: 'b' } as const;
  const decision = { kind: 'decision', id: 'storage' } as const;
  const incoming: Edge[] = [
    { src: a, rel: 'retries', dst },
    { src: b, rel: 'calls', dst },
    { src: decision, rel: 'affects', dst },
    { src: a, rel: 'calls', dst },
    { src: b, rel: 'calls', dst },
  ];
  expect(affectedBy(incoming)).toEqual([decision]);
  expect(referencedBy(incoming).map(({ rel, refs }) => [rel, refs])).toEqual([
    ['calls', [a, b]],
    ['retries', [a]],
  ]);
});

describe('refText', () => {
  it('prints each binding target as the engine does', () => {
    expect(refText({ kind: 'symbol', name: 'graph::Graph' })).toBe('graph::Graph');
    expect(refText({ kind: 'symbol', name: 'Graph', file: 'src/graph.rs' })).toBe(
      'src/graph.rs#Graph',
    );
    expect(refText({ kind: 'label', tag: 'zero_deps' })).toBe('zero_deps');
    expect(refText({ kind: 'glob', pattern: 'crates/core/**' })).toBe('crates/core/**');
    expect(refText({ kind: 'package', name: '@tanstack/react-query' })).toBe(
      '@tanstack/react-query',
    );
  });
});

describe('codeAnchors', () => {
  const runCheck = { kind: 'operation', id: 'ael_engine::run_check' } as const;
  const code = fixtureGraph('self').get(keyOf(runCheck))?.impl_binding?.code ?? [];
  const symbols = code.filter((ref) => ref.kind === 'symbol').map(refText);

  it('shows the declared symbols before the envelope arrives, and anchors symbols only', () => {
    expect(symbols.length).toBeGreaterThan(0);
    expect(codeAnchors(runCheck, code, undefined)).toEqual(
      symbols.map((symbol) => ({ state: 'declared', symbol })),
    );
    const mixed: CodeRef[] = [
      { kind: 'file', path: 'src/lib.rs' },
      { kind: 'symbol', name: 'check', file: 'src/session.rs' },
      { kind: 'label', tag: 'zero_deps' },
    ];
    expect(codeAnchors(runCheck, mixed, undefined)).toEqual([
      { state: 'declared', symbol: 'src/session.rs#check' },
    ]);
  });

  it('resolves only this entity’s anchors from the envelope', () => {
    const env = fixture('self/context/operation.ael_engine.run_check.json', ContextEnvelope);
    const out = codeAnchors(runCheck, code, env);
    expect(out.map((a) => a.state)).toEqual(symbols.map(() => 'clean'));
    const own = env.resolved_anchors.filter((a) => keyOf(a.entity) === keyOf(runCheck));
    expect(out.map((a) => ('file' in a ? a.file : ''))).toEqual(
      symbols.map((s) => own.find((a) => a.anchor === s)?.file ?? ''),
    );
  });

  it('marks dirty and unresolved anchors', () => {
    const drift = fixture(
      'scenarios/drift/context-operation.command_table.key_write_cmd.json',
      ContextEnvelope,
    );
    const write = { kind: 'operation', id: 'command_table::key_write_cmd' } as const;
    const symbol = (name: string): CodeRef => ({ kind: 'symbol', name });
    expect(
      codeAnchors(write, [symbol('server::call'), symbol('server::processCommand')], drift).map(
        (a) => a.state,
      ),
    ).toEqual(['clean', 'dirty']);
    const redis = fixture('redis/context/operation.rdb.bgsave_cmd.json', ContextEnvelope);
    const bgsave = { kind: 'operation', id: 'rdb::bgsave_cmd' } as const;
    expect(
      codeAnchors(bgsave, [symbol('rdb::bgsaveCommand'), symbol('rdb::rdbSaveBackground')], redis),
    ).toEqual([
      { state: 'unresolved', symbol: 'rdb::bgsaveCommand' },
      { state: 'unresolved', symbol: 'rdb::rdbSaveBackground' },
    ]);
  });
});
