// The five diagram layouts, held to the same geometric properties on every fixture instance and
// every measurer: labels do not overlap, no stroke crosses a label, nothing leaves the drawing.
// The Hegel suite (`properties.test.ts`) fuzzes the same layouts' invariants on generated input.
import { describe, expect, it } from 'vitest';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type {
  ComponentSpec,
  FlowSpec,
  OperationFootprint,
  ParsedTradeoff,
  StateSpec,
} from '../ael/schema';
import { bodyOf, ContextEnvelope, forbidTarget, triggerSource, usedTarget } from '../ael/schema';
import { fixture, fixtureGraph, WORKSPACES } from '../testing/live';
import { layoutBlastRadius } from './BlastRadius.layout';
import { layoutBoundaryMatrix } from './BoundaryMatrix.layout';
import { FLOW_WIDTH, layoutFlowLine, stepText } from './FlowLine.layout';
import type { Drawing, Label } from './geometry';
import type { Measure } from './measure';
import { layoutStateRail, RAIL_WIDTH } from './StateRail.layout';
import { BEAM_WIDTH, layoutTradeoffBeam } from './TradeoffBeam.layout';
import {
  GRAPH_WORKSPACES,
  labelOverlaps,
  MEASURERS,
  outOfBounds,
  strokeCrossings,
  tally,
} from './testing';

/** Every fixture instance of a drawing, under every measurer, held to the shared properties. */
function layouts<Case extends { name: string }, Geometry extends Drawing>(
  cases: readonly Case[],
  layout: (testCase: Case, measure: Measure) => Geometry,
  check: (testCase: Case, drawing: Geometry, measurer: string) => void,
): void {
  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      it.each(cases.map((testCase) => [testCase.name, testCase] as const))(
        '%s',
        (_name, testCase) => {
          const drawing = layout(testCase, measure);
          expect(labelOverlaps(drawing), 'label boxes overlap').toEqual([]);
          expect(strokeCrossings(drawing), 'a stroke crosses a label').toEqual([]);
          expect(outOfBounds(drawing), 'drawn outside the drawing').toEqual([]);
          check(testCase, drawing, name);
        },
      );
    });
  }
}

it('draws the fixtures’ hard instances, under every measurer', () => {
  expect(stateCases.map((c) => c.name)).toEqual(
    expect.arrayContaining(['redis state.rdb_child', 'sqlite state.file_lock']),
  );
  expect(flowCases.some((c) => stepsOf(c.spec).some((s) => s.on_error !== undefined))).toBe(true);
  expect(beamCases.length).toBeGreaterThan(0);
  expect(blastCases.filter((c) => c.footprint !== undefined).length).toBeGreaterThan(1);
  expect(GRAPH_WORKSPACES).toEqual(expect.arrayContaining([...WORKSPACES]));
  // A component that uses what it forbids: two marks on one cell of the matrix.
  const crossed = GRAPH_WORKSPACES.filter((ws) => {
    const marks = new Set(expectedMarks(componentSpecs(ws)));
    return marks
      .values()
      .some((m) => m.includes(' uses ') && marks.has(m.replace(' uses ', ' forbids ')));
  });
  expect(crossed).not.toEqual([]);
});

const refs = (labels: readonly Label[]) =>
  tally(labels.flatMap((l) => (l.content.kind === 'ref' ? [keyOf(l.content.key)] : [])));

// ---------------------------------------------------------------- StateRail

const stateCases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('state').flatMap((detail) => {
    const body = bodyOf(detail.entity.body);
    if (body.kind !== 'state' || body.spec.phases === undefined) {
      return [];
    }
    return [{ name: `${ws} ${keyOf(detail.entity.key)}`, spec: body.spec, graph }];
  });
});

const conditions = (spec: StateSpec) =>
  (spec.transitions ?? []).flatMap((t) => (t.condition === undefined ? [] : [t.condition]));

describe('layoutStateRail', () => {
  layouts(
    stateCases,
    (stateCase, measure) =>
      layoutStateRail({ spec: stateCase.spec, graph: stateCase.graph }, measure),
    (stateCase, drawing) => {
      expect(drawing.transitions.map((t) => t.index).sort((a, b) => a - b)).toEqual(
        (stateCase.spec.transitions ?? []).map((_, i) => i),
      );
      expect(refs(drawing.labels)).toEqual(
        tally((stateCase.spec.transitions ?? []).flatMap((t) => t.via.map((v) => keyOf(v)))),
      );
      const notes = drawing.labels.flatMap((label) =>
        label.content.kind === 'text' && label.content.role === 'note' ? label.content.lines : [],
      );
      expect(tally(notes)).toEqual(tally(conditions(stateCase.spec)));
      // Every declared state once, on the line or off it.
      expect(tally([...drawing.stations, ...drawing.offLine].map((s) => s.state))).toEqual(
        tally((stateCase.spec.phases ?? []).map((p) => p.name)),
      );
      expect(drawing.width).toBeGreaterThanOrEqual(RAIL_WIDTH);
    },
  );
});

// ---------------------------------------------------------------- FlowLine

// The workspaces declare no on_error step; the flow-on-error scenario adds one.
const flowCases = [...WORKSPACES, 'scenarios/flow-on-error'].flatMap((ws) => {
  const graph = fixtureGraph(ws);
  const flows = graph.byKind('flow');
  return (
    ws === 'scenarios/flow-on-error'
      ? flows.filter((detail) => detail.entity.key.id === 'bgsave_snapshot')
      : flows
  ).flatMap((detail) => {
    const body = bodyOf(detail.entity.body);
    return body.kind === 'flow'
      ? [{ name: `${ws} ${keyOf(detail.entity.key)}`, spec: body.spec, graph }]
      : [];
  });
});
const stepsOf = (spec: FlowSpec) => spec.steps ?? [];

describe('layoutFlowLine', () => {
  layouts(
    flowCases,
    (flowCase, measure) => layoutFlowLine({ spec: flowCase.spec, graph: flowCase.graph }, measure),
    (flowCase, drawing) => {
      const steps = stepsOf(flowCase.spec);
      expect(drawing.rows.map((r) => r.step)).toEqual(steps.map((_, i) => i));
      for (const row of drawing.rows) {
        const step = steps[row.step];
        const shown = row.content.content;
        if (step?.run === undefined) {
          expect(shown.kind === 'text' && shown.lines.join(' ')).toBe(stepText(step?.action ?? ''));
        } else {
          expect(shown.kind === 'ref' && keyOf(shown.key)).toBe(keyOf(step.run));
        }
        expect(drawing.labels).toContain(row.content);
      }
      // Every entity the flow names, as often as it names it.
      expect(refs(drawing.labels)).toEqual(
        tally(
          [
            ...(flowCase.spec.triggered_by ?? []).map(triggerSource),
            ...(flowCase.spec.recovers ?? []),
            ...steps.flatMap((s) => [s.run, s.on_error].filter((k) => k !== undefined)),
            ...(flowCase.spec.preserves ?? []),
          ].map(keyOf),
        ),
      );
      // A handler branches off below its own step, before the next one.
      for (const [i, row] of drawing.rows.entries()) {
        const handler = steps[row.step]?.on_error;
        if (handler === undefined) {
          continue;
        }
        const next = drawing.rows[i + 1]?.y ?? drawing.height;
        const branch = drawing.labels.filter(
          (label) =>
            label.content.kind === 'ref' &&
            keyOf(label.content.key) === keyOf(handler) &&
            label.box.y > row.y &&
            label.box.y < next,
        );
        expect(branch).toHaveLength(1);
      }
      // Within the declared width, the steps stacked top to bottom.
      expect(drawing.width).toBe(FLOW_WIDTH);
      const ys = drawing.rows.map((r) => r.y);
      expect(ys).toEqual(ys.toSorted((a, b) => a - b));
      expect(new Set(ys).size).toBe(ys.length);
    },
  );
});

// ---------------------------------------------------------------- TradeoffBeam

const beamCases = GRAPH_WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('tradeoff').flatMap((detail) =>
    (detail.tradeoffs ?? []).map((tradeoff: ParsedTradeoff) => ({
      name: `${ws} ${keyOf(tradeoff.key)}`,
      tradeoff,
      graph,
    })),
  );
});

describe('layoutTradeoffBeam', () => {
  layouts(
    beamCases,
    (beamCase, measure) => layoutTradeoffBeam(beamCase, measure),
    (beamCase, drawing, measurer) => {
      const sides = beamCase.tradeoff.sides ?? [];
      expect(drawing.sides.map((s) => s.index).sort()).toEqual(sides.map((_, i) => i));
      for (const beamSide of drawing.sides) {
        const side = sides[beamSide.index];
        expect(beamSide.item.content.kind === 'ref' && keyOf(beamSide.item.content.key)).toBe(
          side && keyOf(side.item),
        );
        if (side?.direction === 'improves') {
          expect(beamSide.box.x + beamSide.box.w).toBeLessThanOrEqual(drawing.fulcrum.x);
        } else {
          expect(beamSide.box.x).toBeGreaterThanOrEqual(drawing.fulcrum.x + drawing.fulcrum.w);
        }
      }
      expect(drawing.width).toBeGreaterThanOrEqual(BEAM_WIDTH);
      if (measurer !== 'wide') {
        expect(drawing.width).toBe(BEAM_WIDTH);
      }
    },
  );
});

// ---------------------------------------------------------------- BlastRadius

const footprints = new Map<string, OperationFootprint>(
  [
    'redis/context/operation.bgsave_cmd.json',
    'self/context/operation.run_check.json',
    'self/context/component.ael_engine.json',
    'self/context/state.engine_session.json',
  ].flatMap((path) =>
    (fixture(path, ContextEnvelope).operation_footprints ?? []).map(
      (f) => [`${path.split('/')[0]} ${keyOf(f.operation)}`, f] as const,
    ),
  ),
);

const blastCases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('operation').flatMap((detail) => {
    const body = bodyOf(detail.entity.body);
    if (body.kind !== 'operation') {
      return [];
    }
    const name = `${ws} ${keyOf(detail.entity.key)}`;
    const base = { key: detail.entity.key, spec: body.spec, graph };
    const footprint = footprints.get(name);
    return [
      { name, ...base, footprint: undefined },
      ...(footprint === undefined ? [] : [{ name: `${name} + footprint`, ...base, footprint }]),
    ];
  });
});

/** `keys` without the entities `exclude` names, by key. */
const minus = (keys: readonly EntityKey[] = [], exclude: readonly EntityKey[] = []) =>
  keys.filter((key) => !exclude.some((excluded) => keyOf(excluded) === keyOf(key)));
const union = (keys: readonly EntityKey[] = [], extra: readonly EntityKey[] = []) => [
  ...keys,
  ...minus(extra, keys),
];

describe('layoutBlastRadius', () => {
  layouts(
    blastCases,
    (blastCase, measure) => layoutBlastRadius(blastCase, measure),
    (blastCase, drawing) => {
      const sections = drawing.sections;
      const footprint = blastCase.footprint;
      // Every read, write, call and transitive extra shown exactly once.
      expect({
        reads: refs(sections.reads),
        writes: refs(sections.writes),
        calls: refs(sections.calls),
        viaReads: refs(sections.viaReads),
        viaWrites: refs(sections.viaWrites),
      }).toEqual({
        reads: tally((blastCase.spec.reads ?? []).map(keyOf)),
        writes: tally((blastCase.spec.writes ?? []).map(keyOf)),
        calls: tally(union(blastCase.spec.calls, footprint?.transitive_calls).map(keyOf)),
        viaReads: tally(minus(footprint?.transitive_reads, blastCase.spec.reads).map(keyOf)),
        viaWrites: tally(minus(footprint?.transitive_writes, blastCase.spec.writes).map(keyOf)),
      });
      for (const label of Object.values(sections).flat()) {
        expect(drawing.labels.filter((x) => x === label)).toHaveLength(1);
      }
      // A side holds a caption over its refs, and nothing at all when it has none.
      const beside = drawing.labels.filter(
        (label) =>
          label.content.kind !== 'plate' && label.box.y < drawing.plate.y + drawing.plate.h,
      );
      const count = (refCount: number) => (refCount === 0 ? 0 : refCount + 1);
      expect(beside.filter((label) => label.box.x < drawing.plate.x)).toHaveLength(
        count(sections.reads.length),
      );
      expect(beside.filter((label) => label.box.x > drawing.plate.x)).toHaveLength(
        count(sections.writes.length),
      );
      for (const label of sections.reads) {
        expect(label.box.x + label.box.w).toBeLessThan(drawing.plate.x);
      }
      for (const label of sections.writes) {
        expect(label.box.x).toBeGreaterThan(drawing.plate.x + drawing.plate.w);
      }
    },
  );
});

// ---------------------------------------------------------------- BoundaryMatrix

const componentSpecs = (ws: string) =>
  new Map(
    fixtureGraph(ws)
      .byKind('component')
      .flatMap((detail) => {
        const body = bodyOf(detail.entity.body);
        return body.kind === 'component' ? [[keyOf(detail.entity.key), body.spec] as const] : [];
      }),
  );

const externKeys = (ws: string) =>
  fixtureGraph(ws)
    .byKind('extern')
    .map((detail) => keyOf(detail.entity.key));

const expectedMarks = (specs: ReadonlyMap<string, ComponentSpec>) =>
  [...specs].flatMap(([src, spec]) => [
    ...(spec.uses ?? [])
      .filter((d) => d.kind === 'component' || d.kind === 'extern')
      .map((d) => `${src} uses ${keyOf(usedTarget(d))}`),
    ...(spec.forbids ?? []).map((d) => `${src} forbids ${keyOf(forbidTarget(d))}`),
    ...(spec.parent === undefined ? [] : [`${keyOf(spec.parent)} contains ${src}`]),
  ]);

describe('layoutBoundaryMatrix', () => {
  layouts(
    GRAPH_WORKSPACES.map((ws) => ({ name: ws, ws })),
    (boundaryCase, measure) => layoutBoundaryMatrix(fixtureGraph(boundaryCase.ws), measure),
    (boundaryCase, drawing) => {
      const specs = componentSpecs(boundaryCase.ws);
      const externs = new Set(externKeys(boundaryCase.ws));
      const order = drawing.rows.map((r) => keyOf(r.key));
      expect(order.toSorted()).toEqual([...specs.keys(), ...externs].sort());
      // Every uses/forbids/contains relation between components and externs exactly once.
      expect(drawing.marks.map((m) => `${order[m.row]} ${m.kind} ${order[m.col]}`).sort()).toEqual(
        expectedMarks(specs).sort(),
      );
      // Parents before children, externs last.
      for (const [key, spec] of specs) {
        if (spec.parent !== undefined) {
          expect(order.indexOf(keyOf(spec.parent))).toBeLessThan(order.indexOf(key));
        }
      }
      const external = order.map((k) => externs.has(k));
      expect(external).toEqual(external.toSorted((a, b) => Number(a) - Number(b)));
    },
  );
});
