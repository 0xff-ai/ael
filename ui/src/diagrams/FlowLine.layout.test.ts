import { describe, expect, it } from 'vitest';
import { keyOf } from '../ael/keys';
import { bodyOf, stepMeta } from '../ael/schema';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { FLOW_WIDTH, layoutFlowLine, stepText } from './FlowLine.layout';
import { labelOverlaps, MEASURERS, outOfBounds, strokeCrossings } from './testing';

// The workspaces declare no on_error step; the flow-on-error scenario adds one.
const cases = [...WORKSPACES, 'scenarios/flow-on-error'].flatMap((ws) => {
  const graph = fixtureGraph(ws);
  const flows = graph.byKind('flow');
  return (
    ws === 'scenarios/flow-on-error'
      ? flows.filter((d) => d.entity.key.id === 'bgsave_snapshot')
      : flows
  ).flatMap((d) => {
    const body = bodyOf(d.entity.body);
    return body.kind === 'flow'
      ? [{ name: `${ws} ${keyOf(d.entity.key)}`, spec: body.spec, graph }]
      : [];
  });
});

// No captured flow declares effects it has, only ones it forbids; this one turns a forbid into a has.
const forbidding = cases.find((c) => (c.spec.effects?.forbids ?? []).length > 0);
if (forbidding !== undefined) {
  cases.push({
    ...forbidding,
    name: `${forbidding.name} (forbids as has)`,
    spec: { ...forbidding.spec, effects: { has: forbidding.spec.effects?.forbids ?? [] } },
  });
}

describe('layoutFlowLine', () => {
  it('covers every mode', () => {
    expect(new Set(cases.map((c) => c.spec.mode))).toEqual(
      new Set(['pipeline', 'loop', 'reconcile', 'recovery']),
    );
  });

  it('covers an on_error branch', () => {
    expect(
      cases.some((c) => (c.spec.steps ?? []).some((s) => stepMeta(s).on_error !== undefined)),
    ).toBe(true);
  });

  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      for (const c of cases) {
        describe(c.name, () => {
          const g = layoutFlowLine({ spec: c.spec, graph: c.graph }, measure);
          const steps = c.spec.steps ?? [];

          it('no two label boxes overlap', () => {
            expect(labelOverlaps(g)).toEqual([]);
          });

          it('no stroke crosses a label box', () => {
            expect(strokeCrossings(g)).toEqual([]);
          });

          it('draws every step exactly once, in declared order, with what it runs', () => {
            expect(g.rows.map((r) => r.step)).toEqual(steps.map((_, i) => i));
            for (const row of g.rows) {
              const raw = steps[row.step];
              const run = raw === undefined ? undefined : stepMeta(raw).target;
              const shown = row.content.content;
              if (typeof run === 'string') {
                expect(shown.kind === 'text' && shown.lines.join(' ')).toBe(stepText(run));
              } else {
                expect(shown.kind === 'ref' && keyOf(shown.key)).toBe(run && keyOf(run));
              }
              expect(g.labels).toContain(row.content);
            }
          });

          it('labels each on_error branch once, naming its handler', () => {
            const branches = g.labels.filter(
              (l) => l.content.kind === 'text' && l.content.lines.join(' ') === 'On error',
            );
            const handlers = steps.flatMap((s) => {
              const onError = stepMeta(s).on_error;
              return onError === undefined ? [] : [onError];
            });
            expect(branches).toHaveLength(handlers.length);
            for (const h of handlers) {
              expect(
                g.labels.some((l) => l.content.kind === 'ref' && keyOf(l.content.key) === keyOf(h)),
              ).toBe(true);
            }
          });

          it('draws the declared and the forbidden effects, each once', () => {
            const stamps = g.labels.flatMap((l) =>
              l.content.kind === 'stamp' ? [`${l.content.tone} ${l.content.text}`] : [],
            );
            const effects = c.spec.effects;
            expect(stamps.sort()).toEqual(
              [
                ...(effects?.has ?? []).map((e) => `direct ${e}`),
                ...(effects?.forbids ?? []).map((e) => `forbidden ${e}`),
              ].sort(),
            );
          });

          it('stays within the declared width', () => {
            expect(g.width).toBe(FLOW_WIDTH);
            expect(outOfBounds(g)).toEqual([]);
          });

          it('stacks the steps top to bottom', () => {
            const ys = g.rows.map((r) => r.y);
            expect(ys).toEqual([...ys].sort((a, b) => a - b));
            expect(new Set(ys).size).toBe(ys.length);
          });
        });
      }
    });
  }
});
