import { describe, expect, it } from 'vitest';
import type { Box } from '../diagrams/geometry';
import { MEASURERS } from '../diagrams/testing';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import type { AtlasDrawing } from './geometry';
import { project, systemView } from './projection';
import { boxAnatomy, SystemDrawings } from './systemDrawing';
import { fittingZoom } from './systemLayout';
import { ALL_OPEN, geometryProblems, lineProblems } from './testing';

const normal = MEASURERS.find((m) => m.name === 'normal')?.measure ?? (() => 0);

/** The room the map has: a laptop, one with the pane open, a desk monitor, a phone. */
const AREAS = [
  { w: 1079, h: 735 },
  { w: 616, h: 735 },
  { w: 2199, h: 1275 },
  { w: 336, h: 600 },
] as const;

/** What no line may cross: every closed box. */
const solidOf = ({ geometry }: AtlasDrawing): Box[] =>
  geometry.nodes.filter((node) => node.label === undefined).map(({ box }) => box);

/** What the lines at rest get wrong: an end off its box, or a line through a box. */
function restingProblems(drawing: AtlasDrawing): string[] {
  const edges = new Map(drawing.projection.edges.map((edge) => [edge.id, edge]));
  const boxes = new Map(drawing.geometry.nodes.map(({ key, box }) => [key, box]));
  return drawing.geometry.edges.flatMap(({ id, points }) => {
    const from = boxes.get(edges.get(id)?.src ?? '');
    const to = boxes.get(edges.get(id)?.dst ?? '');
    return from === undefined || to === undefined
      ? [`${id} joins no boxes`]
      : lineProblems(points, { from, to, solid: solidOf(drawing) }).map((p) => `${id}: ${p}`);
  });
}

describe('SystemDrawings', () => {
  for (const ws of WORKSPACES) {
    it(`${ws}: the boxes and the lines are sound at every size`, async () => {
      const graph = fixtureGraph(ws);
      const views = [
        systemView(graph, undefined, true),
        systemView(graph, 'none', false),
        ALL_OPEN(graph),
      ];
      for (const view of views) {
        const projection = project(graph, { kind: 'system' }, view);
        const drawings = new SystemDrawings(projection, graph, normal);
        const routed = projection.edges.filter((edge) => edge.route);
        for (const area of AREAS) {
          const drawing = await drawings.drawingFor(area);
          const name = `${view.open.size} open in ${area.w}x${area.h}`;
          expect(geometryProblems(drawing.geometry, routed), name).toEqual([]);
          expect(restingProblems(drawing), name).toEqual([]);
        }
      }
    });
  }

  it('says what every card is while that stays readable, and no card where it does not', async () => {
    const graph = fixtureGraph('kubernetes');
    const projection = project(graph, { kind: 'system' });
    const drawings = new SystemDrawings(projection, graph, normal);
    const saying = async (area: { w: number; h: number }) => {
      const { geometry, cards } = await drawings.drawingFor(area);
      const closed = geometry.nodes.filter((node) => node.label === undefined);
      const silent = closed.filter((node) => cards.get(node.key)?.tile?.statement === undefined);
      return { silent: silent.length, closed: closed.length, zoom: fittingZoom(geometry, area) };
    };
    const roomy = await saying({ w: 2199, h: 1275 });
    expect(roomy.silent).toBe(0);
    expect(roomy.zoom).toBeGreaterThan(0.9);
    const tight = await saying({ w: 616, h: 460 });
    expect(tight.silent).toBe(tight.closed);
  });

  it('draws one line between two boxes that use each other', async () => {
    const graph = fixtureGraph('self');
    const component = { kind: 'component' as const };
    const node = (id: string) => ({
      key: `component.${id}`,
      entity: { ...component, id },
      members: [],
      stub: false,
      interior: false,
    });
    const uses = (src: string, dst: string) => ({
      id: `${src} uses ${dst}`,
      src: `component.${src}`,
      dst: `component.${dst}`,
      rel: 'uses' as const,
      upper: `component.${src}`,
      route: true,
    });
    const projection = {
      level: { kind: 'system' as const },
      nodes: [node('a'), node('b')],
      edges: [uses('a', 'b'), uses('b', 'a')],
      rail: [],
      standsFor: new Map(),
    };
    const drawings = new SystemDrawings(projection, graph, normal);
    const { geometry } = await drawings.drawingFor(AREAS[0]);
    const [there, back] = geometry.edges;
    expect.assert(there !== undefined && back !== undefined, 'both uses are drawn');
    expect(there.points).toEqual(back.points.toReversed());
  });
});

describe('boxAnatomy', () => {
  for (const ws of WORKSPACES) {
    it(`${ws}: a line ends on each part the box shows`, () => {
      const graph = fixtureGraph(ws);
      const projection = project(graph, { kind: 'system' });
      for (const w of [372, 224]) {
        const anatomy = boxAnatomy(projection, graph, normal, w);
        const [host] = anatomy?.drawing.geometry.nodes ?? [];
        expect.assert(
          anatomy !== undefined && host !== undefined,
          `${ws} has a closed box to explain`,
        );
        const { drawing, parts } = anatomy;
        const tile = drawing.cards.get(host.key)?.tile;
        expect([...parts.keys()]).toEqual(expect.arrayContaining(['kind', 'name']));
        expect(parts.has('statement')).toBe(tile?.statement !== undefined);
        const { box } = host;
        for (const [part, { x, y }] of parts) {
          expect(x >= box.x && x <= box.x + box.w, `${part} at x ${x}`).toBe(true);
          expect(y >= box.y && y <= box.y + box.h, `${part} at y ${y}`).toBe(true);
        }
      }
    });
  }
});
