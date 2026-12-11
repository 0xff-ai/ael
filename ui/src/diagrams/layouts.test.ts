// The five diagram layouts, held to the same geometric properties on every fixture instance and
// every measurer: labels do not overlap, no stroke crosses a label, nothing leaves the drawing.
// The Hegel suite (`properties.test.ts`) fuzzes the same layouts' invariants on generated input.
import { describe, expect, it } from 'vitest';
import { type EntityKey, keyOf } from '../ael/keys';
import {
  bodyOf,
  type ComponentSpec,
  ContextEnvelope,
  type FlowSpec,
  forbidTarget,
  type OperationFootprint,
  type ParsedTradeoff,
  type StateSpec,
  stepMeta,
  useTarget,
} from '../ael/schema';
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

const refs = (labels: readonly Label[]) =>
  tally(labels.flatMap((l) => (l.content.kind === 'ref' ? [keyOf(l.content.key)] : [])));

// ---------------------------------------------------------------- StateRail

const stateCases = WORKSPACES.flatMap((ws) => {
  const graph = fixtureGraph(ws);
  return graph.byKind('state').flatMap((d) => {
    const body = bodyOf(d.entity.body);
    if (body.kind !== 'state' || body.spec.phases === undefined) return [];
    return [{ name: `${ws} ${keyOf(d.entity.key)}`, spec: body.spec, graph }];
  });
});

const conditions = (spec: StateSpec) =>
  (spec.transitions ?? []).flatMap((t) => (t.condition === undefined ? [] : [t.condition]));

describe('layoutStateRail', () => {
  it('draws the hard instances', () => {
    expect(stateCases.map((c) => c.name)).toEqual(
      expect.arrayContaining([
        'redis state.rdb::rdb_child',
        'kubernetes state.apiserver::pods',
        'stripe state.payment_intents::payment_intent',
        'sqlite state.pager::file_lock',
      ]),
    );
  });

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
        tally(c.spec.phases ?? []),
      );
      expect(g.width).toBeGreaterThanOrEqual(RAIL_WIDTH);
    },
  );
});

// ---------------------------------------------------------------- FlowLine

// The workspaces declare no on_error step; the flow-on-error scenario adds one. No captured flow
// declares the effects it has, only ones it forbids; one case turns a forbid into a has.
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
const forbidding = flowCases.find((c) => (c.spec.effects?.forbids ?? []).length > 0);
if (forbidding !== undefined) {
  flowCases.push({
    ...forbidding,
    name: `${forbidding.name} (forbids as has)`,
    spec: { ...forbidding.spec, effects: { has: forbidding.spec.effects?.forbids ?? [] } },
  });
}

const stepsOf = (spec: FlowSpec) => spec.steps ?? [];

describe('layoutFlowLine', () => {
  it('covers every mode and an on_error branch', () => {
    expect(new Set(flowCases.map((c) => c.spec.mode))).toEqual(
      new Set(['pipeline', 'loop', 'reconcile', 'recovery']),
    );
    expect(
      flowCases.some((c) => stepsOf(c.spec).some((s) => stepMeta(s).on_error !== undefined)),
    ).toBe(true);
  });

  layouts(
    flowCases,
    (c, measure) => layoutFlowLine({ spec: c.spec, graph: c.graph }, measure),
    (c, g) => {
      const steps = stepsOf(c.spec);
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
      // Each on_error branch once, naming its handler.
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
      // The declared and the forbidden effects, each once.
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
  it('has the fixtures’ tradeoffs', () => {
    expect(beamCases.length).toBeGreaterThan(0);
  });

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
        expect(
          tally(
            s.measures.flatMap((l) => (l.content.kind === 'ref' ? [keyOf(l.content.key)] : [])),
          ),
        ).toEqual(tally((side?.measures ?? []).map(keyOf)));
      }
      expect(g.width).toBeGreaterThanOrEqual(BEAM_WIDTH);
      if (measurer !== 'wide') expect(g.width).toBe(BEAM_WIDTH);
    },
  );
});

// ---------------------------------------------------------------- BlastRadius

const footprints = new Map<string, OperationFootprint>(
  [
    'redis/context/operation.rdb.bgsave_cmd.json',
    'self/context/operation.ael_engine.run_check.json',
    'self/context/component.ael_engine.json',
    'self/context/state.ael_engine.engine_session.json',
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
    if (body.kind !== 'operation') return [];
    const name = `${ws} ${keyOf(d.entity.key)}`;
    const base = { key: d.entity.key, spec: body.spec, graph };
    const footprint = footprints.get(name);
    return [
      { name, ...base, footprint: undefined },
      ...(footprint === undefined ? [] : [{ name: `${name} + footprint`, ...base, footprint }]),
    ];
  });
});

const stamps = (labels: readonly Label[], tone: string) =>
  tally(
    labels.flatMap((l) =>
      l.content.kind === 'stamp' && l.content.tone === tone ? [l.content.text] : [],
    ),
  );
/** `a` without the entities `b` already names, by key. */
const minus = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) =>
  a.filter((x) => !b.some((y) => keyOf(y) === keyOf(x)));
const union = (a: readonly EntityKey[] = [], b: readonly EntityKey[] = []) => [
  ...a,
  ...minus(b, a),
];

describe('layoutBlastRadius', () => {
  it('tests footprints from context fixtures, with transitive extras', () => {
    expect(blastCases.filter((c) => c.footprint !== undefined).map((c) => c.name)).toEqual(
      expect.arrayContaining([
        'self operation.ael_engine::run_check + footprint',
        'redis operation.rdb::bgsave_cmd + footprint',
      ]),
    );
  });

  layouts(
    blastCases,
    (c, measure) => layoutBlastRadius(c, measure),
    (c, g) => {
      const s = g.sections;
      const keys = (ls: readonly Label[]) => refs(ls);
      expect(keys(s.reads)).toEqual(tally((c.spec.reads ?? []).map(keyOf)));
      expect(keys(s.writes)).toEqual(tally((c.spec.writes ?? []).map(keyOf)));
      expect(stamps(s.effects, 'direct')).toEqual(tally(c.spec.effects?.has ?? []));
      expect(stamps(s.effects, 'forbidden')).toEqual(tally(c.spec.effects?.forbids ?? []));
      expect(keys(s.calls)).toEqual(
        tally(union(c.spec.calls, c.footprint?.transitive_calls).map(keyOf)),
      );
      for (const l of Object.values(s).flat()) {
        expect(g.labels.filter((x) => x === l)).toHaveLength(1);
      }
      // A side is captioned only when it has refs.
      const captions = g.labels.flatMap((l) =>
        l.content.kind === 'text' && l.content.role === 'caps' ? l.content.lines : [],
      );
      expect(captions.includes('Reads')).toBe((c.spec.reads ?? []).length > 0);
      expect(captions.includes('Writes')).toBe((c.spec.writes ?? []).length > 0);
      for (const l of s.reads) expect(l.box.x + l.box.w).toBeLessThan(g.plate.x);
      for (const l of s.writes) expect(l.box.x).toBeGreaterThan(g.plate.x + g.plate.w);
      // Only what the footprint reaches beyond the body, once.
      const f = c.footprint;
      expect(keys(s.viaReads)).toEqual(tally(minus(f?.transitive_reads, c.spec.reads).map(keyOf)));
      expect(keys(s.viaWrites)).toEqual(
        tally(minus(f?.transitive_writes, c.spec.writes).map(keyOf)),
      );
      const direct = c.spec.effects?.has ?? [];
      expect(stamps(s.viaEffects, 'inherited')).toEqual(
        tally((f?.transitive_effects ?? []).filter((e) => !direct.includes(e))),
      );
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
    ...(spec.uses ?? []).map((d) => `${src} uses ${keyOf(useTarget(d))}`),
    ...(spec.forbids ?? []).map((d) => `${src} forbids ${keyOf(forbidTarget(d))}`),
    ...(spec.parent === undefined ? [] : [`${keyOf(spec.parent)} contains ${src}`]),
  ]);

describe('layoutBoundaryMatrix', () => {
  it('runs over every fixture graph, scenarios included', () => {
    expect(GRAPH_WORKSPACES).toEqual(
      expect.arrayContaining(['self', 'redis', 'stripe', 'scenarios/forbidden-dep']),
    );
  });

  layouts(
    GRAPH_WORKSPACES.map((ws) => ({ name: ws, ws })),
    (c, measure) => layoutBoundaryMatrix(fixtureGraph(c.ws), measure),
    (c, g) => {
      const specs = componentSpecs(c.ws);
      const order = g.rows.map((r) => keyOf(r.key));
      expect([...order].sort()).toEqual([...specs.keys()].sort());
      // Every uses/forbids/contains relation exactly once, and nothing else.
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
