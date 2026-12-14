import { readFileSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { ZodType } from 'zod';
import { runAel } from '../../scripts/engine';
import { generateSchemas } from '../../scripts/gen-schema';
import { fixture, fixturePaths } from '../testing/live';
import {
  CheckReport,
  ContextEnvelope,
  DiffReport,
  Entity,
  GraphReport,
  HistoryReport,
  MapReport,
  RenderedContext,
  RenderedDiff,
  Rule,
  SourceSlice,
} from './schema';

const repoRoot = () => resolve(import.meta.dirname, '../../..');

// Every engine capture, including the scenario fixtures `scripts/scenarios.ts` writes; a file that no
// rule below recognises fails, so new fixture kinds cannot slip past the schemas.
const RULES: [RegExp, ZodType][] = [
  [/\/rendered\/inspect[^/]*\.json$/, RenderedContext],
  [/\/rendered\/diff[^/]*\.json$/, RenderedDiff],
  [/\/graph\.json$/, GraphReport],
  [/\/map\.json$/, MapReport],
  [/\/check\.json$/, CheckReport],
  [/\/diff[^/]*\.json$/, DiffReport],
  [/\/(history\/[^/]+|history-[^/]+)\.json$/, HistoryReport],
  [/\/(context[^/]*\/[^/]+|context-[^/]+)\.json$/, ContextEnvelope],
];

function schemaFor(path: string): ZodType {
  const rule = RULES.find(([pattern]) => pattern.test(path));
  if (!rule) throw new Error(`no schema rule for fixture ${path}`);
  return rule[1];
}

describe('fixtures', () => {
  it('exist for every workspace', () => {
    for (const ws of ['self', 'redis', 'sqlite', 'kubernetes', 'stripe']) {
      expect(fixturePaths).toContain(`${ws}/graph.json`);
    }
  });

  it.each(fixturePaths)('%s parses strictly and holds no host paths', (path) => {
    const text = JSON.stringify(fixture(path, schemaFor(`/${path}`)));
    expect(text).not.toContain(repoRoot());
    expect(text).not.toContain(realpathSync(tmpdir()));
  });
});

describe('strictness', () => {
  it('rejects a key the engine does not emit', () => {
    const parsed = fixture('self/graph.json', GraphReport);
    const tampered = { ...parsed, matches: [{ ...parsed.matches[0], extraneous: 1 }] };
    expect(GraphReport.safeParse(tampered).success).toBe(false);
  });

  it('rejects a non-component forbid target in graph and context reports', () => {
    const graph = fixture('self/graph.json', GraphReport);
    const ctx = fixture('self/context/component.ael_engine.json', ContextEnvelope);
    const match = graph.matches.find(({ entity }) => 'Component' in entity.body);
    if (!match || !('Component' in match.entity.body)) throw new Error('Expected a component');
    const component = match.entity.body.Component;

    const withForbid = (kind: 'component' | 'operation') => ({
      ...match.entity,
      body: { Component: { ...component, forbids: [{ kind, id: 'target' }] } },
    });
    for (const [kind, accepted] of [
      ['component', true],
      ['operation', false],
    ] as const) {
      const entity = withForbid(kind);
      expect(GraphReport.safeParse({ ...graph, matches: [{ ...match, entity }] }).success).toBe(
        accepted,
      );
      expect(ContextEnvelope.safeParse({ ...ctx, entities: [entity] }).success).toBe(accepted);
    }
  });

  it('rejects a constraint as a flow step target in a graph report', () => {
    const graph = fixture('redis/graph.json', GraphReport);
    const match = graph.matches.find(({ entity }) => 'Flow' in entity.body);
    if (!match || !('Flow' in match.entity.body)) throw new Error('Expected a flow');
    const flow = match.entity.body.Flow;

    for (const [kind, accepted] of [
      ['operation', true],
      ['constraint', false],
    ] as const) {
      const target = { kind, id: 'target' };
      for (const step of [target, { target, action: 'recover' }]) {
        const entity = { ...match.entity, body: { Flow: { ...flow, steps: [step] } } };
        expect(GraphReport.safeParse({ ...graph, matches: [{ ...match, entity }] }).success).toBe(
          accepted,
        );
      }
    }
  });

  it('rejects source totals beyond the Rust integer range', () => {
    const source = { file: 'src/lib.rs', start: 1, end: 1, lines: ['pub fn run() {}'] };
    for (const total of [0, 2 ** 53, Number('18446744073709551615')]) {
      expect(SourceSlice.safeParse({ ...source, total }).success).toBe(true);
    }
    expect(SourceSlice.safeParse({ ...source, total: 1e30 }).success).toBe(false);
  });

  it('preserves own extension keys without changing the map prototype', () => {
    const entity = {
      key: { kind: 'component', id: 'test' },
      body: { Component: { external: false, visibility: 'internal' } },
      title: 'Test',
      statement: '',
    };
    const extra = JSON.parse('{"__proto__":{"nested":1},"constructor":"ok","toString":"ok"}');
    const parsed = Entity.parse({ ...entity, extra });
    expect(Object.keys(parsed.extra ?? {})).toEqual(Object.keys(extra));
    expect(Object.hasOwn(parsed.extra ?? {}, '__proto__')).toBe(true);
    expect(parsed.extra).toEqual(extra);
    expect(Object.getPrototypeOf(parsed.extra)).toBe(Object.prototype);
  });

  it('accepts AgentDiagnostic.doc, verify/rerun-required, EvaluatedCheck check counts, and ResolvedAnchor.locked', () => {
    const check = fixture('self/check.json', CheckReport);
    expect(check.status).toBe('evaluated');
    if (check.status !== 'evaluated') return;
    const extendedCheck = {
      ...check,
      resolved_verifiers: 4,
      total_verifiers: 5,
      diagnostics: [
        {
          severity: 'warning' as const,
          rule: 'verify/rerun-required' as const,
          message: 'code anchored to invariant.wal_before_ack changed',
          entity: { kind: 'invariant' as const, id: 'wal_before_ack' },
          loc: { file: 'src/wal.rs', line: 12 },
          fix_in_code: 'Verify the changed code still upholds this invariant.',
          escalate_hint: 'Refresh .ael/ael.lock if intentional.',
          doc: 'ael doc verify/rerun-required',
        },
      ],
    };
    expect(CheckReport.safeParse(extendedCheck).success).toBe(true);

    const ctx = fixture('self/context/component.ael_engine.json', ContextEnvelope);
    expect(ctx.resolved_anchors.length).toBeGreaterThan(0);
    for (const locked of ['signature', 'verifier', 'label'] as const) {
      const extendedCtx = {
        ...ctx,
        resolved_anchors: [
          { ...ctx.resolved_anchors[0], locked },
          ...ctx.resolved_anchors.slice(1),
        ],
      };
      expect(ContextEnvelope.safeParse(extendedCtx).success).toBe(true);
    }
    const invalidLockCtx = {
      ...ctx,
      resolved_anchors: [
        { ...ctx.resolved_anchors[0], locked: 'bogus' },
        ...ctx.resolved_anchors.slice(1),
      ],
    };
    expect(ContextEnvelope.safeParse(invalidLockCtx).success).toBe(false);
  });

  it('Rule enum matches live `ael doc rules --json` registry', async () => {
    const res = await runAel(repoRoot(), ['doc', 'rules', '--json']);
    expect(res.code, res.stderr).toBe(0);
    const report = JSON.parse(res.stdout) as { sections: { markdown: string }[] };
    const markdown = report.sections[0]?.markdown ?? '';
    const liveSlugs = [...markdown.matchAll(/^\| `([a-z]+\/[a-z-]+)` \|/gm)].map((m) => m[1]);
    expect(liveSlugs).toEqual([...Rule.options]);
  });
});

it('generated artifacts match live `ael dev json-schema --all`', async () => {
  const { code, stdout, stderr } = await runAel(repoRoot(), ['dev', 'json-schema', '--all']);
  expect(code, stderr).toBe(0);
  const generated = generateSchemas(stdout);
  expect(readFileSync(new URL('./schemas.generated.json', import.meta.url), 'utf8')).toBe(
    generated.json,
  );
  expect(readFileSync(new URL('./schema.generated.ts', import.meta.url), 'utf8')).toBe(
    generated.typescript,
  );
});
