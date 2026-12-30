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
function layouts<C extends { name: string }, G extends Drawing>(
  cases: readonly C[],
  layout: (c: C, measure: Measure) => G,
  check: (c: C, g: G, measurer: string) => void,
): void {
  for (const { name, measure } of MEASURERS) {
    describe(`${name} measurer`, () => {
      it.each(cases.map((c) => [c.name, c] as const))('%s', (_name, c) => {
        const g = layout(c, measure);
        expect(labelOverlaps(g), 'label boxes overlap').toEqual([]);
        expect(strokeCrossings(g), 'a stroke crosses a label').toEqual([]);
        expect(outOfBounds(g), 'drawn outside the drawing').toEqual([]);
        check(c, g, name);
      });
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
    return [...marks].some(
      (m) => m.includes(' uses ') && marks.has(m.replace(' uses ', ' forbids ')),
    );
  });
  expect(crossed).not.toEqual([]);
});

const refs = (labels: readonly Label[]) =>
  tally(labels.flatMap((l) => (l.content.kind === 'ref' ? [keyOf(l.content.key)] : [])));

// ---------------------------------------------------------------- StateRail

const stateCases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('state').flatMap((d) => {
    const body = bodyOf(d.entity.body);
    if (body.kind !== 'state' || body.spec.phases === undefined) {
      return [];
    }
    return [{ name: `${ws} ${keyOf(d.entity.key)}`, spec: body.spec, graph }];
  });
});

const conditions = (spec: StateSpec) =>
  (spec.transitions ?? []).flatMap((t) => (t.condition === undefined ? [] : [t.condition]));

describe('layoutStateRail', () => {
  layouts(
    stateCases,
    (c, measure) => layoutStateRail({ spec: c.spec, graph: c.graph }, measure),
    (c, g) => {
      expect(g.transitions.map((t) => t.index).sort((a, b) => a - b)).toEqual(
        (c.spec.transitions ?? []).map((_, i) => i),
      );
      expect(refs(g.labels)).toEqual(
        tally((c.spec.transitions ?? []).flatMap((t) => t.via.map((v) => keyOf(v)))),
      );
      const notes = g.labels.flatMap((l) =>
        l.content.kind === 'text' && l.content.role === 'note' ? l.content.lines : [],
      );
      expect(tally(notes)).toEqual(tally(conditions(c.spec)));
      // Every declared state once, on the line or off it.
      expect(tally([...g.stations, ...g.offLine].map((s) => s.state))).toEqual(
        tally((c.spec.phases ?? []).map((p) => p.name)),
      );
      expect(g.width).toBeGreaterThanOrEqual(RAIL_WIDTH);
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
      ? flows.filter((d) => d.entity.key.id === 'bgsave_snapshot')
      : flows
  ).flatMap((d) => {
    const body = bodyOf(d.entity.body);
    return body.kind === 'flow'
      ? [{ name: `${ws} ${keyOf(d.entity.key)}`, spec: body.spec, graph }]
      : [];
  });
});
const stepsOf = (spec: FlowSpec) => spec.steps ?? [];

describe('layoutFlowLine', () => {
  layouts(
    flowCases,
    (c, measure) => layoutFlowLine({ spec: c.spec, graph: c.graph }, measure),
    (c, g) => {
      const steps = stepsOf(c.spec);
      expect(g.rows.map((r) => r.step)).toEqual(steps.map((_, i) => i));
      for (const row of g.rows) {
        const step = steps[row.step];
        const shown = row.content.content;
        if (step?.run === undefined) {
          expect(shown.kind === 'text' && shown.lines.join(' ')).toBe(stepText(step?.action ?? ''));
        } else {
          expect(shown.kind === 'ref' && keyOf(shown.key)).toBe(keyOf(step.run));
        }
        expect(g.labels).toContain(row.content);
      }
      // Every entity the flow names, as often as it names it.
      expect(refs(g.labels)).toEqual(
        tally(
          [
            ...(c.spec.triggered_by ?? []).map(triggerSource),
            ...(c.spec.recovers ?? []),
            ...steps.flatMap((s) => [s.run, s.on_error].filter((k) => k !== undefined)),
            ...(c.spec.preserves ?? []),
          ].map(keyOf),
        ),
      );
      // A handler branches off below its own step, before the next one.
      for (const [i, row] of g.rows.entries()) {
        const handler = steps[row.step]?.on_error;
        if (handler === undefined) {
          continue;
        }
        const next = g.rows[i + 1]?.y ?? g.height;
        const branch = g.labels.filter(
          (l) =>
            l.content.kind === 'ref' &&
            keyOf(l.content.key) === keyOf(handler) &&
            l.box.y > row.y &&
            l.box.y < next,
        );
        expect(branch).toHaveLength(1);
      }
      // Within the declared width, the steps stacked top to bottom.
      expect(g.width).toBe(FLOW_WIDTH);
      const ys = g.rows.map((r) => r.y);
      expect(ys).toEqual([...ys].sort((a, b) => a - b));
      expect(new Set(ys).size).toBe(ys.length);
    },
  );
});

// ---------------------------------------------------------------- TradeoffBeam

const beamCases = GRAPH_WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('tradeoff').flatMap((d) =>
    (d.tradeoffs ?? []).map((tradeoff: ParsedTradeoff) => ({
      name: `${ws} ${keyOf(tradeoff.key)}`,
      tradeoff,
      graph,
    })),
  );
});

describe('layoutTradeoffBeam', () => {
  layouts(
    beamCases,
    (c, measure) => layoutTradeoffBeam(c, measure),
    (c, g, measurer) => {
      const sides = c.tradeoff.sides ?? [];
      expect(g.sides.map((s) => s.index).sort()).toEqual(sides.map((_, i) => i));
      for (const s of g.sides) {
        const side = sides[s.index];
        expect(s.item.content.kind === 'ref' && keyOf(s.item.content.key)).toBe(
          side && keyOf(side.item),
        );
        if (side?.direction === 'improves') {
          expect(s.box.x + s.box.w).toBeLessThanOrEqual(g.fulcrum.x);
        } else {
          expect(s.box.x).toBeGreaterThanOrEqual(g.fulcrum.x + g.fulcrum.w);
        }
      }
      expect(g.width).toBeGreaterThanOrEqual(BEAM_WIDTH);
      if (measurer !== 'wide') {
        expect(g.width).toBe(BEAM_WIDTH);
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
  return graph.byKind('operation').flatMap((d) => {
    const body = bodyOf(d.entity.body);
    if (body.kind !== 'operation') {
      return [];
    }
    const name = `${ws} ${keyOf(d.entity.key)}`;
    const base = { key: d.entity.key, spec: body.spec, graph };
    const footprint = footprints.get(name);
    return [
      { name, ...base, footprint: undefined },
      ...(footprint === undefined ? [] : [{ name: `${name} + footprint`, ...base, footprint }]),
    ];
  });
});

/** `a` without the entities `b` already names, by key. */
const minus = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) =>
  a.filter((x) => !b.some((y) => keyOf(y) === keyOf(x)));
const union = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) => [
  ...a,
  ...minus(b, a),
];

describe('layoutBlastRadius', () => {
  layouts(
    blastCases,
    (c, measure) => layoutBlastRadius(c, measure),
    (c, g) => {
      const s = g.sections;
      const f = c.footprint;
      // Every read, write, call and transitive extra shown exactly once.
      expect({
        reads: refs(s.reads),
        writes: refs(s.writes),
        calls: refs(s.calls),
        viaReads: refs(s.viaReads),
        viaWrites: refs(s.viaWrites),
      }).toEqual({
        reads: tally((c.spec.reads ?? []).map(keyOf)),
        writes: tally((c.spec.writes ?? []).map(keyOf)),
        calls: tally(union(c.spec.calls, f?.transitive_calls).map(keyOf)),
        viaReads: tally(minus(f?.transitive_reads, c.spec.reads).map(keyOf)),
        viaWrites: tally(minus(f?.transitive_writes, c.spec.writes).map(keyOf)),
      });
      for (const l of Object.values(s).flat()) {
        expect(g.labels.filter((x) => x === l)).toHaveLength(1);
      }
      // A side holds a caption over its refs, and nothing at all when it has none.
      const beside = g.labels.filter(
        (l) => l.content.kind !== 'plate' && l.box.y < g.plate.y + g.plate.h,
      );
      const count = (n: number) => (n === 0 ? 0 : n + 1);
      expect(beside.filter((l) => l.box.x < g.plate.x)).toHaveLength(count(s.reads.length));
      expect(beside.filter((l) => l.box.x > g.plate.x)).toHaveLength(count(s.writes.length));
      for (const l of s.reads) {
        expect(l.box.x + l.box.w).toBeLessThan(g.plate.x);
      }
      for (const l of s.writes) {
        expect(l.box.x).toBeGreaterThan(g.plate.x + g.plate.w);
      }
    },
  );
});

// ---------------------------------------------------------------- BoundaryMatrix

const componentSpecs = (ws: string) =>
  new Map(
    fixtureGraph(ws)
      .byKind('component')
      .flatMap((d) => {
        const body = bodyOf(d.entity.body);
        return body.kind === 'component' ? [[keyOf(d.entity.key), body.spec] as const] : [];
      }),
  );

const expectedMarks = (specs: ReadonlyMap<string, ComponentSpec>) =>
  [...specs].flatMap(([src, spec]) => [
    ...(spec.uses ?? [])
      .filter((d) => d.kind === 'component')
      .map((d) => `${src} uses ${keyOf(usedTarget(d))}`),
    ...(spec.forbids ?? []).map((d) => `${src} forbids ${keyOf(forbidTarget(d))}`),
    ...(spec.parent === undefined ? [] : [`${keyOf(spec.parent)} contains ${src}`]),
  ]);

describe('layoutBoundaryMatrix', () => {
  layouts(
    GRAPH_WORKSPACES.map((ws) => ({ name: ws, ws })),
    (c, measure) => layoutBoundaryMatrix(fixtureGraph(c.ws), measure),
    (c, g) => {
      const specs = componentSpecs(c.ws);
      const order = g.rows.map((r) => keyOf(r.key));
      expect([...order].sort()).toEqual([...specs.keys()].sort());
      // Every uses/forbids/contains relation between components exactly once, and nothing else.
      expect(g.marks.map((m) => `${order[m.row]} ${m.kind} ${order[m.col]}`).sort()).toEqual(
        expectedMarks(specs).sort(),
      );
      // Parents before children, externals last.
      for (const [key, spec] of specs) {
        if (spec.parent !== undefined && !spec.external) {
          expect(order.indexOf(keyOf(spec.parent))).toBeLessThan(order.indexOf(key));
        }
      }
      const external = order.map((k) => specs.get(k)?.external === true);
      expect(external).toEqual([...external].sort((a, b) => Number(a) - Number(b)));
    },
  );
});
