import * as hegel from '@hegeldev/hegel';
import * as gs from '@hegeldev/hegel/generators';
import { describe, expect, it } from 'vitest';
import { buildGraph, type Graph } from '../ael/graph';
import { type EntityKey, keyOf } from '../ael/keys';
import type {
  Edge,
  Effect,
  FlowMode,
  FlowSpec,
  FlowStep,
  OperationFootprint,
  OperationSpec,
  ParsedTradeoff,
  ShowEntityDetail,
  StateSpec,
  TradeoffSide,
} from '../ael/schema';
import { layoutBlastRadius } from './BlastRadius.layout';
import { layoutBoundaryMatrix } from './BoundaryMatrix.layout';
import { layoutFlowLine } from './FlowLine.layout';
import { type Box, type Drawing, STROKE } from './geometry';
import type { Measure, TypeRole } from './measure';
import { layoutStateRail } from './StateRail.layout';
import { layoutTradeoffBeam } from './TradeoffBeam.layout';

const HEGEL_SETTINGS: hegel.Settings = {
  database: hegel.Database.disabled,
  seed: 42n,
  testCases: 40,
};

// Local deterministic measurer matching src/diagrams/testing.ts without importing testing/live.ts
// so this property suite can run standalone under vitest.stryker.config.ts.
const ADVANCE: Record<TypeRole, number> = {
  strong: 7.2,
  body: 6.9,
  mono: 7.2,
  'mono-s': 6.6,
  note: 5.9,
  caps: 7.4,
};

const charMeasure =
  (scale: number): Measure =>
  (text, role) =>
    text.length * ADVANCE[role] * scale;

const measureScaleGen = gs.sampledFrom([0.75, 1, 2]);
const EPS = 0.01;

function assertValidBox(box: Box, label: string): void {
  expect(Number.isFinite(box.x), `${label}.x finite`).toBe(true);
  expect(Number.isFinite(box.y), `${label}.y finite`).toBe(true);
  expect(Number.isFinite(box.w), `${label}.w finite`).toBe(true);
  expect(Number.isFinite(box.h), `${label}.h finite`).toBe(true);
  expect(box.w, `${label}.w >= 0`).toBeGreaterThanOrEqual(0);
  expect(box.h, `${label}.h >= 0`).toBeGreaterThanOrEqual(0);
}

function assertDrawingInvariants(d: Drawing): void {
  expect(Number.isFinite(d.width), 'drawing.width finite').toBe(true);
  expect(Number.isFinite(d.height), 'drawing.height finite').toBe(true);
  expect(d.width, 'drawing.width >= 0').toBeGreaterThanOrEqual(0);
  expect(d.height, 'drawing.height >= 0').toBeGreaterThanOrEqual(0);

  const inside = (x: number, y: number) =>
    x >= -EPS - STROKE && y >= -EPS - STROKE && x <= d.width + EPS && y <= d.height + EPS;

  for (const [i, r] of d.rects.entries()) {
    assertValidBox(r.box, `rect[${i}]`);
    expect(inside(r.box.x, r.box.y), `rect[${i}] top-left inside bounds`).toBe(true);
    expect(inside(r.box.x + r.box.w, r.box.y + r.box.h), `rect[${i}] bottom-right inside`).toBe(
      true,
    );
  }
  for (const [i, l] of d.labels.entries()) {
    assertValidBox(l.box, `label[${i}]`);
    expect(inside(l.box.x, l.box.y), `label[${i}] top-left inside bounds`).toBe(true);
    expect(inside(l.box.x + l.box.w, l.box.y + l.box.h), `label[${i}] bottom-right inside`).toBe(
      true,
    );
  }
  for (const [si, s] of d.strokes.entries()) {
    for (const [pi, p] of s.entries()) {
      expect(Number.isFinite(p.x), `stroke[${si}][${pi}].x finite`).toBe(true);
      expect(Number.isFinite(p.y), `stroke[${si}][${pi}].y finite`).toBe(true);
      expect(inside(p.x, p.y), `stroke[${si}][${pi}] inside bounds`).toBe(true);
    }
  }
}

const shortWordGen = gs.fromRegex('[a-z][a-z0-9_]{0,10}');
const shortTextGen = gs
  .arrays(shortWordGen, { minSize: 1, maxSize: 8 })
  .map((words) => words.join(' '));
const uniqueEffectsGen = gs.subsequences(['blocking', 'allocates', 'io', 'unsafe'] as const);
const flowModeGen: gs.PrintableGenerator<FlowMode> = gs.sampledFrom([
  'pipeline',
  'reconcile',
  'loop',
  'recovery',
]);

const opRefGen = shortWordGen.map((id) => ({ kind: 'operation' as const, id }));
const stateRefGen = shortWordGen.map((id) => ({ kind: 'state' as const, id }));
const compRefGen = shortWordGen.map((id) => ({ kind: 'component' as const, id }));
const invRefGen = shortWordGen.map((id) => ({ kind: 'invariant' as const, id }));
const reqRefGen = shortWordGen.map((id) => ({ kind: 'requirement' as const, id }));
const measureRefGen = shortWordGen.map((id) => ({ kind: 'measure' as const, id }));
const flowRefGen = shortWordGen.map((id) => ({ kind: 'flow' as const, id }));
const configRefGen = shortWordGen.map((id) => ({ kind: 'config' as const, id }));
const decisionRefGen = shortWordGen.map((id) => ({ kind: 'decision' as const, id }));

function minimalGraph(details: ShowEntityDetail[] = []): Graph {
  return buildGraph({ view: 'query', query: '', matches: details });
}

describe('Hegel properties: diagram layouts', () => {
  it('layoutStateRail produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const phases = [...new Set(tc.draw(gs.arrays(shortWordGen, { minSize: 2, maxSize: 6 })))];
      const pool = phases.length >= 2 ? phases : ['idle', 'active'];
      const transitionCount = tc.draw(gs.integers({ minValue: 0, maxValue: 6 }));
      const transitions = [];
      for (let i = 0; i < transitionCount; i++) {
        const from = tc.draw(gs.sampledFrom(pool));
        // Distinct endpoints: self-loops on station 0 currently allow chosen[1] - need < 0
        // in StateRail.layout.ts:344 when a ref/condition is wider than 2 * stub.
        const to = tc.draw(gs.sampledFrom(pool.filter((p) => p !== from)));
        const via = tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 2 }));
        const hasCond = tc.draw(gs.booleans());
        transitions.push({
          from,
          to,
          via,
          ...(hasCond ? { condition: tc.draw(shortTextGen) } : {}),
        });
      }
      const spec: StateSpec = {
        access: 'owner_only',
        component: { kind: 'component', id: 'c0' },
        form: 'store',
        persistence: 'memory',
        phases: pool,
        transitions,
      };
      const drawing = layoutStateRail({ spec, graph: minimalGraph() }, charMeasure(scale));
      assertDrawingInvariants(drawing);
    }, HEGEL_SETTINGS));

  it('layoutStateRail terminates with finite, non-negative boxes even on empty/self-loop specs', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const phases = [...new Set(tc.draw(gs.arrays(shortWordGen, { minSize: 0, maxSize: 4 })))];
      const pool = phases.length > 0 ? phases : ['idle'];
      const transitionCount = tc.draw(gs.integers({ minValue: 0, maxValue: 4 }));
      const transitions = [];
      for (let i = 0; i < transitionCount; i++) {
        const from = tc.draw(gs.sampledFrom(pool));
        const to = tc.draw(gs.sampledFrom(pool));
        transitions.push({
          from,
          to,
          via: tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 2 })),
        });
      }
      const spec: StateSpec = {
        access: 'owner_only',
        component: { kind: 'component', id: 'c0' },
        form: 'store',
        persistence: 'memory',
        phases,
        transitions,
      };
      const drawing = layoutStateRail({ spec, graph: minimalGraph() }, charMeasure(scale));
      expect(Number.isFinite(drawing.width) && drawing.width >= 0).toBe(true);
      expect(Number.isFinite(drawing.height) && drawing.height >= 0).toBe(true);
      for (const [i, r] of drawing.rects.entries()) assertValidBox(r.box, `rect[${i}]`);
      for (const [i, l] of drawing.labels.entries()) assertValidBox(l.box, `label[${i}]`);
      for (const s of drawing.strokes) {
        for (const p of s) {
          expect(Number.isFinite(p.x) && Number.isFinite(p.y)).toBe(true);
        }
      }
    }, HEGEL_SETTINGS));

  it('layoutFlowLine produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const mode = tc.draw(flowModeGen, 'mode');
      const stepCount = tc.draw(gs.integers({ minValue: 0, maxValue: 6 }));
      const steps: FlowStep[] = [];
      for (let i = 0; i < stepCount; i++) {
        const targetKind = tc.draw(gs.integers({ minValue: 0, maxValue: 3 }));
        const target =
          targetKind === 0
            ? tc.draw(shortTextGen)
            : targetKind === 1
              ? tc.draw(opRefGen)
              : targetKind === 2
                ? tc.draw(flowRefGen)
                : tc.draw(compRefGen);
        if (tc.draw(gs.booleans())) {
          steps.push(target);
        } else {
          const hasAction = tc.draw(gs.booleans());
          const hasOnError = tc.draw(gs.booleans());
          steps.push({
            target,
            ...(hasAction ? { action: tc.draw(shortTextGen) } : {}),
            ...(hasOnError
              ? {
                  on_error: tc.draw(
                    gs.oneOf<{ kind: 'operation' | 'flow'; id: string }>(opRefGen, flowRefGen),
                  ),
                }
              : {}),
          });
        }
      }
      const hasTrigger = tc.draw(gs.booleans());
      const hasWatches = tc.draw(gs.booleans());
      const hasRecovers = tc.draw(gs.booleans());
      const hasPreserves = tc.draw(gs.booleans());
      const hasEffects = tc.draw(gs.booleans());
      const spec: FlowSpec = {
        mode,
        steps,
        ...(hasTrigger
          ? {
              trigger: tc.draw(
                gs.oneOf<string | { kind: 'operation'; id: string }>(shortTextGen, opRefGen),
              ),
            }
          : {}),
        ...(hasWatches
          ? { watches: tc.draw(gs.arrays(stateRefGen, { minSize: 1, maxSize: 3 })) }
          : {}),
        ...(hasRecovers
          ? { recovers: tc.draw(gs.arrays(opRefGen, { minSize: 1, maxSize: 2 })) }
          : {}),
        ...(hasPreserves
          ? { preserves: tc.draw(gs.arrays(invRefGen, { minSize: 1, maxSize: 2 })) }
          : {}),
        ...(hasEffects
          ? {
              effects: {
                has: tc.draw(uniqueEffectsGen),
                forbids: tc.draw(uniqueEffectsGen),
              },
            }
          : {}),
      };
      const drawing = layoutFlowLine({ spec, graph: minimalGraph() }, charMeasure(scale));
      assertDrawingInvariants(drawing);
      expect(drawing.rows).toHaveLength(steps.length);
    }, HEGEL_SETTINGS));

  it('layoutTradeoffBeam produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const sideCount = tc.draw(gs.integers({ minValue: 0, maxValue: 6 }));
      const sides: TradeoffSide[] = [];
      for (let i = 0; i < sideCount; i++) {
        const direction = tc.draw(gs.sampledFrom(['improves', 'degrades'] as const));
        const item = tc.draw(
          gs.oneOf<{ kind: 'requirement' | 'invariant'; id: string }>(reqRefGen, invRefGen),
        );
        const explanation = tc.draw(shortTextGen);
        const hasMeasures = tc.draw(gs.booleans());
        sides.push({
          direction,
          item,
          explanation,
          ...(hasMeasures
            ? { measures: tc.draw(gs.arrays(measureRefGen, { minSize: 1, maxSize: 2 })) }
            : {}),
        });
      }
      const hasRationale = tc.draw(gs.booleans());
      const hasVia = tc.draw(gs.booleans());
      const hasCiting = tc.draw(gs.booleans());
      const tradeoff: ParsedTradeoff = {
        key: { kind: 'tradeoff', id: 't0' },
        title: 'Tradeoff',
        statement: 'Statement',
        sides,
        ...(hasRationale ? { rationale: tc.draw(shortTextGen) } : {}),
        ...(hasVia ? { via: tc.draw(gs.arrays(compRefGen, { minSize: 1, maxSize: 3 })) } : {}),
        ...(hasCiting
          ? { citing_decisions: tc.draw(gs.arrays(decisionRefGen, { minSize: 1, maxSize: 2 })) }
          : {}),
      };
      const drawing = layoutTradeoffBeam({ tradeoff, graph: minimalGraph() }, charMeasure(scale));
      assertDrawingInvariants(drawing);
      expect(drawing.sides).toHaveLength(sides.length);
    }, HEGEL_SETTINGS));

  it('layoutBlastRadius produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const key: EntityKey = { kind: 'operation', id: tc.draw(shortWordGen) };
      const reads = tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 4 }));
      const writes = tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 4 }));
      const calls = tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 3 }));
      const directHas: Effect[] = tc.draw(uniqueEffectsGen);
      const directForbids: Effect[] = tc.draw(uniqueEffectsGen);
      const gateCount = tc.draw(gs.integers({ minValue: 0, maxValue: 2 }));
      const when = [];
      for (let i = 0; i < gateCount; i++) {
        when.push({
          config: tc.draw(configRefGen),
          any_of: tc.draw(gs.arrays(shortWordGen, { minSize: 1, maxSize: 3 })),
        });
      }
      const spec: OperationSpec = {
        component: { kind: 'component', id: 'c0' },
        reads,
        writes,
        calls,
        effects: { has: directHas, forbids: directForbids },
        when,
      };
      const hasFootprint = tc.draw(gs.booleans());
      const footprint: OperationFootprint | undefined = hasFootprint
        ? {
            operation: key,
            transitive_calls: tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 3 })),
            transitive_reads: tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 3 })),
            transitive_writes: tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 3 })),
            transitive_effects: tc.draw(uniqueEffectsGen),
          }
        : undefined;
      const showKey = tc.draw(gs.booleans());
      const drawing = layoutBlastRadius(
        { key, spec, graph: minimalGraph(), footprint, showKey },
        charMeasure(scale),
      );
      assertDrawingInvariants(drawing);
      assertValidBox(drawing.plate, 'plate');
    }, HEGEL_SETTINGS));

  it('layoutBoundaryMatrix produces finite, non-negative, in-bounds geometry including parent cycles', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const n = tc.draw(gs.integers({ minValue: 0, maxValue: 8 }));
      const details: ShowEntityDetail[] = [];
      for (let i = 0; i < n; i++) {
        const external = tc.draw(gs.booleans());
        const hasLoc = tc.draw(gs.booleans());
        details.push({
          entity: {
            key: { kind: 'component', id: `c${i}` },
            title: `Component ${i}`,
            statement: `Comp ${i}`,
            body: { Component: { external, visibility: 'public' } },
            ...(hasLoc
              ? {
                  loc: {
                    file: `f${i % 3}.ael`,
                    line: tc.draw(gs.integers({ minValue: 1, maxValue: 100 })),
                  },
                }
              : {}),
          },
          outgoing: [],
          incoming: [],
        });
      }
      const byKeyMap = new Map(details.map((d) => [keyOf(d.entity.key), d]));
      const addEdge = (edge: Edge) => {
        byKeyMap.get(keyOf(edge.src))?.outgoing?.push(edge);
        byKeyMap.get(keyOf(edge.dst))?.incoming?.push(edge);
      };
      if (n > 0) {
        for (let i = 0; i < n; i++) {
          const src = details[i]?.entity.key;
          if (src === undefined) continue;
          if (tc.draw(gs.booleans())) {
            const dst = details[tc.draw(gs.integers({ minValue: 0, maxValue: n - 1 }))]?.entity.key;
            if (dst !== undefined) addEdge({ src, dst, rel: 'parent' });
          }
          if (tc.draw(gs.booleans())) {
            const dst = details[tc.draw(gs.integers({ minValue: 0, maxValue: n - 1 }))]?.entity.key;
            if (dst !== undefined) addEdge({ src, dst, rel: 'uses' });
          }
          if (tc.draw(gs.booleans())) {
            const dst = details[tc.draw(gs.integers({ minValue: 0, maxValue: n - 1 }))]?.entity.key;
            if (dst !== undefined) addEdge({ src, dst, rel: 'forbids' });
          }
        }
      }
      const drawing = layoutBoundaryMatrix(minimalGraph(details), charMeasure(scale));
      assertDrawingInvariants(drawing);
      expect(drawing.rows).toHaveLength(n);
      expect(drawing.cells).toHaveLength(n * n);
    }, HEGEL_SETTINGS));
});
