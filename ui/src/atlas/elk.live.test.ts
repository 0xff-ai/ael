import { isDeepStrictEqual } from 'node:util';
import { describe, expect, it } from 'vitest';
import type { Graph } from '../ael/graph';
import { buildGraph } from '../ael/graph';
import type { GraphReport } from '../ael/schema';
import { MEASURERS } from '../diagrams/testing';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { elbow, layoutAtlas } from './elk';
import { atlasDrawing } from './geometry';
import { openParam, project, systemView } from './projection';
import { ALL_OPEN, geometryProblems } from './testing';

const normal = MEASURERS.find((m) => m.name === 'normal')?.measure ?? (() => 0);

const routed = (p: ReturnType<typeof project>) => p.edges.filter((e) => e.route);

describe('atlas layout', () => {
  for (const ws of WORKSPACES) {
    it(`${ws}: the default system level is sound`, async () => {
      const graph = fixtureGraph(ws);
      const d = await atlasDrawing(project(graph, { kind: 'system' }), graph, normal);
      expect(geometryProblems(d.geometry, routed(d.projection))).toEqual([]);
    });

    // A system small enough to read whole already opens everything by default.
    const graph = fixtureGraph(ws);
    const whole = project(graph, { kind: 'system' }, ALL_OPEN(graph));
    if (isDeepStrictEqual(whole, project(graph, { kind: 'system' }))) {
      continue;
    }
    it(`${ws}: the whole system, every container open, is sound`, async () => {
      const d = await atlasDrawing(whole, graph, normal);
      expect(geometryProblems(d.geometry, routed(d.projection))).toEqual([]);
    });
  }

  it('draws the same layout whatever order its input comes in', async () => {
    const nodes = ['c', 'a', 'b', 'd'].map((key) => ({
      key,
      w: 100,
      h: 34,
      members: [],
      side: false,
    }));
    const links = [
      { id: 'a uses b', src: 'a', dst: 'b', upper: 'a' },
      { id: 'c uses d', src: 'c', dst: 'd', upper: 'c' },
      { id: 'a uses d', src: 'a', dst: 'd', upper: 'a' },
    ];
    const one = await layoutAtlas({ nodes, links });
    const two = await layoutAtlas({ nodes: [...nodes].reverse(), links: [...links].reverse() });
    expect(two).toEqual(one);
  });

  it('runs a link from its upper end down, and returns its points from src to dst', async () => {
    const nodes = ['a', 'b'].map((key) => ({ key, w: 100, h: 34, members: [], side: false }));
    const g = await layoutAtlas({
      nodes,
      links: [{ id: 'b impl a', src: 'b', dst: 'a', upper: 'a' }],
    });
    const a = g.nodes.find((n) => n.key === 'a');
    const b = g.nodes.find((n) => n.key === 'b');
    expect(a !== undefined && b !== undefined && a.box.y < b.box.y).toBe(true);
    const e = g.edges[0];
    expect(e?.points[0]?.y).toBeCloseTo(b?.box.y ?? Number.NaN);
    expect(e?.points.at(-1)?.y).toBeCloseTo((a?.box.y ?? 0) + (a?.box.h ?? 0));
  });

  it('sizes open containers tightly to their children while honoring minimum header width', async () => {
    const g = await layoutAtlas({
      nodes: [
        {
          key: 'wide_container',
          w: 280,
          h: 32,
          side: false,
          members: [
            { key: 'a', w: 100, h: 32, members: [], side: false },
            { key: 'b', w: 100, h: 32, members: [], side: false },
          ],
        },
      ],
      links: [],
    });
    const parent = g.nodes.find((n) => n.key === 'wide_container');
    const a = g.nodes.find((n) => n.key === 'a');
    expect(parent).toBeDefined();
    expect(a).toBeDefined();
    // Minimum header width is honored without transposing width into height.
    expect(parent?.box.w).toBeGreaterThanOrEqual(280);
    expect(parent?.box.h).toBeLessThan(280);
    // Not enough room under the members for another row of them.
    const bottom = (b: { y: number; h: number } | undefined) => (b?.y ?? 0) + (b?.h ?? 0);
    expect(bottom(parent?.box) - bottom(a?.box)).toBeLessThan(a?.box.h ?? 0);
  });

  it('frames a scoped level, its stubs outside the frame', async () => {
    const graph = fixtureGraph('self');
    const p = project(graph, { kind: 'scope', component: 'component.ael_engine' });
    const d = await atlasDrawing(p, graph, normal);
    expect(d.geometry.frame).toBeDefined();
    expect(geometryProblems(d.geometry, routed(p))).toEqual([]);
  });

  it('routes an unrouted edge orthogonally from one box to the other', () => {
    const a = { x: 0, y: 0, w: 100, h: 34 };
    const b = { x: 200, y: 100, w: 100, h: 34 };
    const pts = elbow(a, b);
    expect(pts[0]).toEqual({ x: 50, y: 34 });
    expect(pts.at(-1)).toEqual({ x: 250, y: 100 });
    for (let i = 1; i < pts.length; i++) {
      const p = pts[i - 1];
      const q = pts[i];
      expect(p?.x === q?.x || p?.y === q?.y).toBe(true);
    }
    const side = elbow({ x: 0, y: 0, w: 100, h: 34 }, { x: 200, y: 10, w: 100, h: 34 });
    expect(side[0]).toEqual({ x: 100, y: 17 });
    expect(side.at(-1)).toEqual({ x: 200, y: 27 });
  });
});

/**
 * A deep system shaped like SQLite's: a core of four subsystems (three parts each), an
 * extensions container of six, and ten standalone components; uses run across them, one
 * implied by two others, and a subsystem forbids an extension.
 */
function deepSystem(): Graph {
  const key = (id: string) => ({ kind: 'component' as const, id });
  const edges: { src: string; rel: string; dst: string }[] = [];
  const ids: string[] = ['core', 'ext'];
  for (const g of ['btree', 'vdbe', 'pager', 'vfs']) {
    ids.push(g);
    edges.push({ src: g, rel: 'parent', dst: 'core' });
    for (const i of [1, 2, 3]) {
      ids.push(`${g}_${i}`);
      edges.push({ src: `${g}_${i}`, rel: 'parent', dst: g });
    }
  }
  for (const i of [1, 2, 3, 4, 5, 6]) {
    ids.push(`ext_${i}`);
    edges.push({ src: `ext_${i}`, rel: 'parent', dst: 'ext' });
  }
  for (const i of [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]) {
    ids.push(`tool_${i}`);
  }
  edges.push(
    { src: 'vdbe', rel: 'uses', dst: 'btree' },
    { src: 'btree', rel: 'uses', dst: 'pager' },
    { src: 'vdbe', rel: 'uses', dst: 'pager' },
    { src: 'pager', rel: 'uses', dst: 'vfs' },
    { src: 'ext_1', rel: 'uses', dst: 'vdbe_2' },
    { src: 'tool_1', rel: 'uses', dst: 'vdbe' },
    { src: 'vfs', rel: 'forbids', dst: 'ext' },
  );
  const matches = ids.map((id) => ({
    entity: { key: key(id), title: id.replaceAll('_', ' '), statement: '' },
    outgoing: edges
      .filter((e) => e.src === id)
      .map((e) => ({ ...e, src: key(e.src), dst: key(e.dst) })),
    incoming: edges
      .filter((e) => e.dst === id)
      .map((e) => ({ ...e, src: key(e.src), dst: key(e.dst) })),
  }));
  return buildGraph({ matches } as unknown as GraphReport);
}

describe('system view', () => {
  it('opens only the primary root of a deep system, its subsystems closed into cards', () => {
    const graph = deepSystem();
    const view = systemView(graph, undefined, undefined);
    expect([...view.open]).toEqual(['component.core']);
    const p = project(graph, { kind: 'system' }, view);
    const core = p.nodes.find((n) => n.key === 'component.core');
    expect(core?.open).toBe(true);
    const vfs = core?.members.find((m) => m.key === 'component.vfs');
    expect(vfs?.parts).toBe(3);
    expect(vfs?.rolled).toEqual({ uses: 0, forbids: 1 });
    const ext = p.nodes.find((n) => n.key === 'component.ext');
    expect(ext?.open).toBeUndefined();
    expect(ext?.parts).toBe(6);
    // Its parts' uses roll up onto the card: ext_1 uses part of the VDBE.
    expect(ext?.rolled).toEqual({ uses: 1, forbids: 0 });
    expect(p.standsFor.get('component.ext_1')).toBe('component.ext');
  });

  it('lays a deep system out legibly: a 1104x810 canvas shows it above 85%', async () => {
    const graph = deepSystem();
    const d = await atlasDrawing(project(graph, { kind: 'system' }), graph, normal);
    const fit = Math.min(1104 / d.geometry.width, 810 / d.geometry.height);
    expect(fit).toBeGreaterThan(0.85);
    expect(geometryProblems(d.geometry, routed(d.projection))).toEqual([]);
  });

  it('opens every container of a system small enough to read whole', () => {
    const graph = fixtureGraph('redis');
    const view = systemView(graph, undefined, undefined);
    expect(view.open.has('component.persistence')).toBe(true);
  });

  it('opens only the primary root of self by default, and draws a flat system whole with interfaces', () => {
    const selfView = systemView(fixtureGraph('self'), undefined, undefined);
    expect([...selfView.open]).toEqual(['component.core']);
    const flat = buildGraph({
      matches: ['a', 'b'].map((id) => ({
        entity: { key: { kind: 'component', id }, title: id, statement: '' },
        outgoing: [],
        incoming: [],
      })),
    } as unknown as GraphReport);
    const view = systemView(flat, undefined, undefined);
    expect(view.open.size).toBe(0);
    expect(view.ports).toBe(true);
  });

  it('reads all, none and a key list from the URL', () => {
    const graph = deepSystem();
    expect(systemView(graph, 'none', undefined).open.size).toBe(0);
    const all = systemView(graph, 'all', undefined);
    expect(all.ports).toBe(true);
    expect(all.open.has('component.core')).toBe(true);
    expect(all.open.has('component.ext')).toBe(true);
    const listed = systemView(graph, 'component.ext,component.nope', true);
    expect([...listed.open]).toEqual(['component.ext']);
    expect(listed.ports).toBe(true);
  });

  it('writes the default open set as no param, and an empty one as none', () => {
    const graph = deepSystem();
    expect(openParam(graph, new Set(['component.core']))).toBeUndefined();
    expect(openParam(graph, new Set())).toBe('none');
    expect(openParam(graph, new Set(['component.ext', 'component.core']))).toBe(
      'component.core,component.ext',
    );
  });

  it('leaves a use another chain of uses implies out of the resting skeleton', () => {
    const graph = deepSystem();
    const p = project(graph, { kind: 'system' }, ALL_OPEN(graph));
    expect(p.edges.find((e) => e.id === 'component.vdbe uses component.pager')?.route).toBe(false);
    const uses = p.edges.filter((e) => e.rel === 'uses');
    const routedUses = uses.filter((e) => e.route);
    expect(routedUses.length).toBeGreaterThan(0);
    expect(p.edges.filter((e) => e.rel === 'forbids').every((e) => !e.route)).toBe(true);
    // Every reduced use is still reachable through the routed ones.
    const next = Map.groupBy(routedUses, (e) => e.src);
    const reaches = (from: string, to: string) => {
      const seen = new Set<string>();
      const stack = [from];
      while (stack.length > 0) {
        const at = stack.pop() as string;
        if (at === to) {
          return true;
        }
        if (seen.has(at)) {
          continue;
        }
        seen.add(at);
        for (const e of next.get(at) ?? []) {
          stack.push(e.dst);
        }
      }
      return false;
    };
    for (const e of uses.filter((u) => !u.route)) {
      expect(reaches(e.src, e.dst), e.id).toBe(true);
    }
  });
});
