// The lines of a lit box that the layout left out, because a longer path implies them. libavoid
// routes them around the boxes and the titles that the layout placed, so nothing moves. libavoid is
// WebAssembly, loaded on first use.
import type { Avoid } from 'libavoid-js';
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs } from '../diagrams/geometry';
import type { AtlasGeometry, LayoutLink } from './elk';
import { simplify } from './elk';
import { clickBox } from './nodeStyle';

/** Between a line and a box it passes. */
const CLEAR = 9;
/** Between two lines that run side by side. */
const APART = 8;
/** What a bend costs, in px of a longer line. */
const BEND = 40;
/** The class of every pin: a line may leave or reach a box at any of them. */
const ANY_PIN = 1;

let loading: Promise<Avoid> | undefined;

/** libavoid, loaded once. */
export function loadAvoid(): Promise<Avoid> {
  loading ??= import('libavoid-js').then(async ({ AvoidLib }) => {
    await AvoidLib.load();
    return AvoidLib.getInstance();
  });
  return loading;
}

const toRect = ({ x, y, w, h }: Box) => ({ x, y, width: w, height: h });

/**
 * A line for each of `links`, by link id, from `src` to `dst`: at right angles, around every closed
 * box and every open container's title, and beside the lines at rest where there is room. A line to
 * an open container ends at its title.
 */
export function impliedLines(
  avoid: Avoid,
  { nodes, edges }: AtlasGeometry,
  links: readonly LayoutLink[],
): Map<string, Point[]> {
  const { Router, RouterFlag, RoutingParameter, RoutingOption, ConnDirFlag } = avoid;
  const sides = [
    { x: 0.5, y: 0, directions: ConnDirFlag.ConnDirUp },
    { x: 0.5, y: 1, directions: ConnDirFlag.ConnDirDown },
    { x: 0, y: 0.5, directions: ConnDirFlag.ConnDirLeft },
    { x: 1, y: 0.5, directions: ConnDirFlag.ConnDirRight },
  ];
  const router = new Router(RouterFlag.OrthogonalRouting);
  try {
    router.setRoutingParameter(RoutingParameter.shapeBufferDistance, CLEAR);
    router.setRoutingParameter(RoutingParameter.idealNudgingDistance, APART);
    router.setRoutingParameter(RoutingParameter.segmentPenalty, BEND);
    router.setRoutingOption(RoutingOption.nudgeOrthogonalSegmentsConnectedToShapes, true);
    const shapes = new Map(
      nodes.map((node) => {
        const shape = router.addShape(toRect(clickBox(node)));
        for (const side of sides) {
          // Lines may share a side: libavoid moves them apart.
          shape.addPin({ classId: ANY_PIN, ...side }).setExclusive(false);
        }
        return [node.key, shape];
      }),
    );
    // A straight line between two fixed points stays in place, and libavoid keeps the others off it.
    for (const [start, end] of edges.flatMap(({ points }) => [...adjacentPairs(points)])) {
      router.addConnector(start, end);
    }
    const connectors = links.flatMap(({ id, src, dst }) => {
      const [from, to] = [shapes.get(src), shapes.get(dst)];
      if (from === undefined || to === undefined) {
        return [];
      }
      const connector = router.addConnector(
        { shape: from, pin: ANY_PIN },
        { shape: to, pin: ANY_PIN },
      );
      return [{ id, connector }];
    });
    router.processTransaction();
    return new Map(connectors.map(({ id, connector }) => [id, simplify(connector.displayRoute())]));
  } finally {
    router.delete();
  }
}
