import * as hegel from '@hegeldev/hegel';
import * as gs from '@hegeldev/hegel/generators';
import { match } from 'ts-pattern';
import { describe, expect, it } from 'vitest';
import type { Graph } from '../ael/graph';
import { buildGraph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type {
  Edge,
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
import type { Box, Drawing } from './geometry';
import { STROKE } from './geometry';
import { charMeasure } from './measurer';
import { layoutStateRail } from './StateRail.layout';
import { layoutTradeoffBeam } from './TradeoffBeam.layout';

const HEGEL_SETTINGS: hegel.Settings = {
  database: hegel.Database.disabled,
  seed: 42n,
  testCases: 40,
};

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

function assertDrawingInvariants(drawing: Drawing): void {
  expect(Number.isFinite(drawing.width), 'drawing.width finite').toBe(true);
  expect(Number.isFinite(drawing.height), 'drawing.height finite').toBe(true);
  expect(drawing.width, 'drawing.width >= 0').toBeGreaterThanOrEqual(0);
  expect(drawing.height, 'drawing.height >= 0').toBeGreaterThanOrEqual(0);

  const inside = (x: number, y: number) =>
    x >= -EPS - STROKE &&
    y >= -EPS - STROKE &&
    x <= drawing.width + EPS &&
    y <= drawing.height + EPS;

  for (const [i, rect] of drawing.rects.entries()) {
    assertValidBox(rect.box, `rect[${i}]`);
    expect(inside(rect.box.x, rect.box.y), `rect[${i}] top-left inside bounds`).toBe(true);
    expect(
      inside(rect.box.x + rect.box.w, rect.box.y + rect.box.h),
      `rect[${i}] bottom-right inside`,
    ).toBe(true);
  }
  for (const [i, label] of drawing.labels.entries()) {
    assertValidBox(label.box, `label[${i}]`);
    expect(inside(label.box.x, label.box.y), `label[${i}] top-left inside bounds`).toBe(true);
    expect(
      inside(label.box.x + label.box.w, label.box.y + label.box.h),
      `label[${i}] bottom-right inside`,
    ).toBe(true);
  }
  for (const [si, stroke] of drawing.strokes.entries()) {
    for (const [pi, point] of stroke.entries()) {
      expect(Number.isFinite(point.x), `stroke[${si}][${pi}].x finite`).toBe(true);
      expect(Number.isFinite(point.y), `stroke[${si}][${pi}].y finite`).toBe(true);
      expect(inside(point.x, point.y), `stroke[${si}][${pi}] inside bounds`).toBe(true);
    }
  }
}

const shortWordGen = gs.fromRegex('[a-z][a-z0-9_]{0,10}');
const shortTextGen = gs
  .arrays(shortWordGen, { minSize: 1, maxSize: 8 })
  .map((words) => words.join(' '));
const opRefGen = shortWordGen.map((id) => ({ kind: 'operation' as const, id }));
const stateRefGen = shortWordGen.map((id) => ({ kind: 'state' as const, id }));
const compRefGen = shortWordGen.map((id) => ({ kind: 'component' as const, id }));
const externRefGen = shortWordGen.map((id) => ({ kind: 'extern' as const, id }));
const invRefGen = shortWordGen.map((id) => ({ kind: 'invariant' as const, id }));
const reqRefGen = shortWordGen.map((id) => ({ kind: 'requirement' as const, id }));
const flowRefGen = shortWordGen.map((id) => ({ kind: 'flow' as const, id }));
const decisionRefGen = shortWordGen.map((id) => ({ kind: 'decision' as const, id }));

function minimalGraph(details: ShowEntityDetail[] = []): Graph {
  return buildGraph({ view: 'query', query: '', matches: details });
}

function drawStateTransitions(
  tc: hegel.TestCase,
  pool: readonly string[],
  maxCount: number,
): NonNullable<StateSpec['transitions']> {
  const count = tc.draw(gs.integers({ minValue: 0, maxValue: maxCount }));
  const transitions: NonNullable<StateSpec['transitions']> = [];
  for (let i = 0; i < count; i++) {
    const from = tc.draw(gs.sampledFrom(pool));
    const to = tc.draw(gs.sampledFrom(pool));
    const via = tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 2 }));
    const hasCond = tc.draw(gs.booleans());
    transitions.push({
      from: { name: from },
      to: { name: to },
      via,
      ...(hasCond && { condition: tc.draw(shortTextGen) }),
    });
  }
  return transitions;
}

/**
 * The run target of a flow step, drawn by `runKind`: 0 for none, 1 an operation, 2 a flow, and
 * any other value an extern.
 */
function drawRun(tc: hegel.TestCase, runKind: number): FlowStep['run'] {
  return match(runKind)
    .with(0, () => undefined)
    .with(1, () => tc.draw(opRefGen))
    .with(2, () => tc.draw(flowRefGen))
    .otherwise(() => tc.draw(externRefGen));
}

describe('Hegel properties: diagram layouts', () => {
  it('layoutStateRail produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const phases = [...new Set(tc.draw(gs.arrays(shortWordGen, { minSize: 2, maxSize: 6 })))];
      const pool = phases.length >= 2 ? phases : ['idle', 'active'];
      const spec: StateSpec = {
        access: 'owner_only',
        owner: { kind: 'component', id: 'c0' },
        guarantees: { durability: 'Lost on exit.', isolation: 'Whole updates.' },
        phases: pool.map((name) => ({ name })),
        transitions: drawStateTransitions(tc, pool, 6),
      };
      const drawing = layoutStateRail({ spec, graph: minimalGraph() }, charMeasure(scale));
      assertDrawingInvariants(drawing);
    }, HEGEL_SETTINGS));

  it('layoutStateRail keeps self-loops and empty-phase specs finite and strictly in-bounds', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const phases = [...new Set(tc.draw(gs.arrays(shortWordGen, { minSize: 0, maxSize: 4 })))];
      const pool = phases.length > 0 ? phases : ['idle'];
      const spec: StateSpec = {
        access: 'owner_only',
        owner: { kind: 'component', id: 'c0' },
        guarantees: { durability: 'Lost on exit.', isolation: 'Whole updates.' },
        phases: phases.map((name) => ({ name })),
        transitions: drawStateTransitions(tc, pool, 4),
      };
      const drawing = layoutStateRail({ spec, graph: minimalGraph() }, charMeasure(scale));
      assertDrawingInvariants(drawing);
    }, HEGEL_SETTINGS));

  it('layoutFlowLine produces finite, non-negative, in-bounds geometry', () =>
    hegel.test((tc) => {
      const scale = tc.draw(measureScaleGen, 'scale');
      const stepCount = tc.draw(gs.integers({ minValue: 0, maxValue: 6 }));
      const steps: FlowStep[] = [];
      for (let i = 0; i < stepCount; i++) {
        const runKind = tc.draw(gs.integers({ minValue: 0, maxValue: 3 }));
        const run = drawRun(tc, runKind);
        const hasAction = run === undefined || tc.draw(gs.booleans());
        const hasOnError = tc.draw(gs.booleans());
        steps.push({
          run,
          ...(hasAction && { action: tc.draw(shortTextGen) }),
          ...(hasOnError && {
            on_error: tc.draw(
              gs.oneOf<{ kind: 'operation' | 'flow'; id: string }>(opRefGen, flowRefGen),
            ),
          }),
        });
      }
      const hasTrigger = tc.draw(gs.booleans());
      const hasRecovers = tc.draw(gs.booleans());
      const hasPreserves = tc.draw(gs.booleans());
      const spec: FlowSpec = {
        steps,
        ...(hasTrigger && {
          triggered_by: tc
            .draw(
              gs.arrays(
                gs.oneOf<{ kind: 'operation' | 'state'; id: string }>(opRefGen, stateRefGen),
                { minSize: 1, maxSize: 3 },
              ),
            )
            .map((source) =>
              tc.draw(gs.booleans()) ? { ...source, condition: tc.draw(shortTextGen) } : source,
            ),
        }),
        ...(hasRecovers && {
          recovers: tc.draw(
            gs.arrays(
              gs.oneOf<{ kind: 'state' | 'component'; id: string }>(stateRefGen, compRefGen),
              { minSize: 1, maxSize: 2 },
            ),
          ),
        }),
        ...(hasPreserves && {
          preserves: tc.draw(gs.arrays(invRefGen, { minSize: 1, maxSize: 2 })),
        }),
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
        sides.push({ direction, item, explanation });
      }
      const hasRationale = tc.draw(gs.booleans());
      const hasThrough = tc.draw(gs.booleans());
      const hasCiting = tc.draw(gs.booleans());
      const tradeoff: ParsedTradeoff = {
        key: { kind: 'tradeoff', id: 't0' },
        title: 'Tradeoff',
        statement: 'Statement',
        sides,
        ...(hasRationale && { rationale: tc.draw(shortTextGen) }),
        ...(hasThrough && { through: tc.draw(gs.arrays(compRefGen, { minSize: 1, maxSize: 3 })) }),
        ...(hasCiting && {
          citing_decisions: tc.draw(gs.arrays(decisionRefGen, { minSize: 1, maxSize: 2 })),
        }),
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
      const spec: OperationSpec = {
        owner: { kind: 'component', id: 'c0' },
        reads,
        writes,
        calls,
      };
      const hasFootprint = tc.draw(gs.booleans());
      const footprint: OperationFootprint | undefined = hasFootprint
        ? {
            operation: key,
            transitive_calls: tc.draw(gs.arrays(opRefGen, { minSize: 0, maxSize: 3 })),
            transitive_reads: tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 3 })),
            transitive_writes: tc.draw(gs.arrays(stateRefGen, { minSize: 0, maxSize: 3 })),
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
      const componentCount = tc.draw(gs.integers({ minValue: 0, maxValue: 8 }));
      const details: ShowEntityDetail[] = [];
      for (let i = 0; i < componentCount; i++) {
        const external = tc.draw(gs.booleans());
        const hasLoc = tc.draw(gs.booleans());
        details.push({
          entity: {
            key: { kind: external ? 'extern' : 'component', id: `c${i}` },
            title: `${external ? 'Extern' : 'Component'} ${i}`,
            statement: `Comp ${i}`,
            body: external ? { Extern: {} } : { Component: {} },
            ...(hasLoc && {
              loc: {
                file: `f${i % 3}.ael`,
                line: tc.draw(gs.integers({ minValue: 1, maxValue: 100 })),
              },
            }),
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
      if (componentCount > 0) {
        for (let i = 0; i < componentCount; i++) {
          const src = details[i]?.entity.key;
          if (src === undefined) {
            continue;
          }
          if (tc.draw(gs.booleans())) {
            const dst =
              details[tc.draw(gs.integers({ minValue: 0, maxValue: componentCount - 1 }))]?.entity
                .key;
            if (dst !== undefined) {
              addEdge({ src, dst, rel: 'parent' });
            }
          }
          if (tc.draw(gs.booleans())) {
            const dst =
              details[tc.draw(gs.integers({ minValue: 0, maxValue: componentCount - 1 }))]?.entity
                .key;
            if (dst !== undefined) {
              addEdge({ src, dst, rel: 'uses' });
            }
          }
          if (tc.draw(gs.booleans())) {
            const dst =
              details[tc.draw(gs.integers({ minValue: 0, maxValue: componentCount - 1 }))]?.entity
                .key;
            if (dst !== undefined) {
              addEdge({ src, dst, rel: 'forbids' });
            }
          }
        }
      }
      const drawing = layoutBoundaryMatrix(minimalGraph(details), charMeasure(scale));
      assertDrawingInvariants(drawing);
      expect(drawing.rows).toHaveLength(componentCount);
      expect(drawing.cells).toHaveLength(componentCount * componentCount);
    }, HEGEL_SETTINGS));
});
