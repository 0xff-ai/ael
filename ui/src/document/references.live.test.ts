import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import type { CodeRef, Edge } from '../ael/schema';
import { ContextEnvelope } from '../ael/schema';
import { fixture, fixtureGraph } from '../testing/live';
import { affectedBy, codeAnchors, referencedBy, refText } from './references';

it('groups distinct sources per relation and separates decisions', () => {
  const dst = { kind: 'operation', id: 'save' } as const;
  const firstSource = { kind: 'operation', id: 'a' } as const;
  const secondSource = { kind: 'operation', id: 'b' } as const;
  const decision = { kind: 'decision', id: 'storage' } as const;
  const incoming: Edge[] = [
    { src: firstSource, rel: 'retries', dst },
    { src: secondSource, rel: 'calls', dst },
    { src: decision, rel: 'affects', dst },
    { src: firstSource, rel: 'calls', dst },
    { src: secondSource, rel: 'calls', dst },
  ];
  expect(affectedBy(incoming)).toEqual([decision]);
  expect(referencedBy(incoming).map(({ rel, refs }) => [rel, refs])).toEqual([
    ['calls', [firstSource, secondSource]],
    ['retries', [firstSource]],
  ]);
});

describe('refText', () => {
  it('prints each binding target as the engine does', () => {
    expect(refText({ kind: 'symbol', name: 'graph::Graph' })).toBe('graph::Graph');
    expect(refText({ kind: 'glob', pattern: 'crates/core/**' })).toBe('crates/core/**');
    expect(refText({ kind: 'package', name: '@tanstack/react-query' })).toBe(
      '@tanstack/react-query',
    );
  });
});

describe('codeAnchors', () => {
  const runCheck = { kind: 'operation', id: 'run_check' } as const;
  const code = fixtureGraph('self').get(keyOf(runCheck))?.impl_binding?.code ?? [];
  const symbols = code.filter((ref) => ref.kind === 'symbol').map(refText);

  it('shows the declared symbols before the envelope arrives, and anchors symbols only', () => {
    expect(symbols.length).toBeGreaterThan(0);
    expect(codeAnchors(runCheck, code, undefined)).toEqual(
      symbols.map((symbol) => ({ state: 'declared', symbol })),
    );
    const mixed: CodeRef[] = [
      { kind: 'file', path: 'src/lib.rs' },
      { kind: 'symbol', name: 'session::check' },
    ];
    expect(codeAnchors(runCheck, mixed, undefined)).toEqual([
      { state: 'declared', symbol: 'session::check' },
    ]);
  });

  it('resolves only this entity’s anchors from the envelope', () => {
    const env = fixture('self/context/operation.run_check.json', ContextEnvelope);
    const out = codeAnchors(runCheck, code, env);
    expect(out.map((a) => a.state)).toEqual(symbols.map(() => 'clean'));
    const own = env.resolved_anchors.filter((a) => keyOf(a.entity) === keyOf(runCheck));
    expect(out.map((a) => ('file' in a ? a.file : ''))).toEqual(
      symbols.map((s) => own.find((a) => a.anchor === s)?.file ?? ''),
    );
  });

  it('marks dirty and unresolved anchors', () => {
    const drift = fixture('scenarios/drift/context-operation.key_write_cmd.json', ContextEnvelope);
    const write = { kind: 'operation', id: 'key_write_cmd' } as const;
    const symbol = (name: string): CodeRef => ({ kind: 'symbol', name });
    expect(
      codeAnchors(write, [symbol('server::call'), symbol('server::processCommand')], drift).map(
        (a) => a.state,
      ),
    ).toEqual(['clean', 'dirty']);
    const redis = fixture('redis/context/operation.bgsave_cmd.json', ContextEnvelope);
    const bgsave = { kind: 'operation', id: 'bgsave_cmd' } as const;
    expect(
      codeAnchors(bgsave, [symbol('rdb::bgsaveCommand'), symbol('rdb::rdbSaveBackground')], redis),
    ).toEqual([
      { state: 'unresolved', symbol: 'rdb::bgsaveCommand' },
      { state: 'unresolved', symbol: 'rdb::rdbSaveBackground' },
    ]);
  });
});
