import { expect, it } from 'vitest';
import { MEASURERS } from '../diagrams/testing';
import { fixtureGraph, WORKSPACES } from '../testing/live';
import { impliedLines, loadAvoid } from './impliedLines';
import { clickBox } from './nodeStyle';
import { project, systemView } from './projection';
import { SystemDrawings } from './systemDrawing';
import { ALL_OPEN, lineProblems } from './testing';

const normal = MEASURERS.find((m) => m.name === 'normal')?.measure ?? (() => 0);

for (const ws of WORKSPACES) {
  it(`${ws}: a box's implied uses each have a line, clear of every other box`, async () => {
    const graph = fixtureGraph(ws);
    const avoid = await loadAvoid();
    for (const view of [systemView(graph, 'none', false), ALL_OPEN(graph)]) {
      const projection = project(graph, { kind: 'system' }, view);
      const drawings = new SystemDrawings(projection, graph, normal);
      const { geometry } = await drawings.drawingFor({ w: 1079, h: 735 });
      const boxes = new Map(geometry.nodes.map((node) => [node.key, clickBox(node)]));
      const implied = projection.edges.filter((edge) => !edge.route);
      for (const at of boxes.keys()) {
        const links = implied.filter(({ src, dst }) => src === at || dst === at);
        const lines = impliedLines(avoid, geometry, links);
        const problems = links.flatMap(({ id, src, dst }) => {
          const [from, to] = [boxes.get(src), boxes.get(dst)];
          expect.assert(from !== undefined && to !== undefined, `${id} joins two boxes`);
          const solid = [...boxes.values()];
          return lineProblems(lines.get(id) ?? [], { from, to, solid }).map((p) => `${id}: ${p}`);
        });
        expect(problems, `${view.open.size} open, ${at} lit`).toEqual([]);
      }
    }
  });
}
