import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { type CodeRef, ContextEnvelope } from '../ael/schema';
import { fixture, fixtureGraph, WORKSPACES } from '../testing/live';
import { affectedBy, codeAnchors, referencedBy, refText, relationPhrase } from './references';

const GRAPHS = [...WORKSPACES, 'scenarios/security-taint'];

describe('referencedBy', () => {
  it('accounts for every incoming edge once, affects edges going to DECISIONS', () => {
    let edges = 0;
    for (const ws of GRAPHS) {
      for (const d of fixtureGraph(ws).all) {
        const incoming = d.incoming ?? [];
        const grouped = referencedBy(incoming).reduce((n, g) => n + g.refs.length, 0);
        const affects = affectedBy(incoming).length;
        const distinct = new Set(incoming.map((e) => `${e.rel} ${keyOf(e.src)}`)).size;
        expect(grouped + affects, `${ws} ${keyOf(d.entity.key)}`).toBe(distinct);
        expect(affects).toBe(incoming.filter((e) => e.rel === 'affects').length);
        edges += incoming.length;
      }
    }
    expect(edges).toBeGreaterThan(700);
  });

  it('groups by relation phrase in ontology order, refs in kind order then id', () => {
    const run = fixtureGraph('self').get('operation.ael_engine::run_check');
    const groups = referencedBy(run?.incoming ?? []);
    expect(groups.map((g) => g.phrase)).toEqual(['drives', 'called by', 'step of']);
    expect(groups[1]?.refs.map(keyOf)).toEqual([
      'operation.ael_cli::dispatch_cli',
      'operation.ael_cli::enforce_agent_and_git_hooks',
      'operation.ael_cli::serve_uds_daemon',
      'operation.ael_cli::serve_workbench_http',
    ]);
  });

  it('phrases core relations from the target side and keeps extension names', () => {
    expect(relationPhrase('satisfies')).toBe('satisfied by');
    expect(relationPhrase('preserves')).toBe('preserved by');
    expect(relationPhrase('affects')).toBe('affected by');
    expect(relationPhrase('owns_resources')).toBe('owns resources');
  });

  it('collects one entity under several relations without merging them', () => {
    const pods = fixtureGraph('kubernetes').get('state.apiserver::pods');
    const groups = referencedBy(pods?.incoming ?? []);
    const extension = groups.find((g) => g.rel === 'owns_resources');
    expect(extension?.refs.map(keyOf)).toEqual(['component.deployment_controller']);
    expect(groups.find((g) => g.rel === 'watches')?.refs.length).toBeGreaterThan(0);
  });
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
