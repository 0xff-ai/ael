// Test support for the atlas layout: the geometric properties every drawing must hold. Not
// imported by app code.

import type { Graph } from '../ael/graph';
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs } from '../diagrams/geometry';
import { boxesOverlap } from '../diagrams/measurer';
import type { AtlasGeometry } from './elk';
import type { SystemView } from './projection';
import { containersOf } from './projection';

/** Every container open and every interface shown: the whole system at once. */
export const ALL_OPEN = (graph: Graph): SystemView => ({
  open: new Set(containersOf(graph)),
  ports: true,
});

const EPS = 0.5;

const inside = (inner: Box, outer: Box) =>
  inner.x >= outer.x - EPS &&
  inner.y >= outer.y - EPS &&
  inner.x + inner.w <= outer.x + outer.w + EPS &&
  inner.y + inner.h <= outer.y + outer.h + EPS;

/** On `box`'s border, or within a hair of it. */
const onBorder = (point: Point, box: Box) => {
  const inX = point.x >= box.x - EPS && point.x <= box.x + box.w + EPS;
  const inY = point.y >= box.y - EPS && point.y <= box.y + box.h + EPS;
  const atX = Math.abs(point.x - box.x) < EPS || Math.abs(point.x - (box.x + box.w)) < EPS;
  const atY = Math.abs(point.y - box.y) < EPS || Math.abs(point.y - (box.y + box.h)) < EPS;
  return (inX && atY) || (inY && atX);
};

const text = ({ x, y }: Point) => `${x},${y}`;

/** Whether the run from `start` to `end` passes through the inside of `box`, not along its edge. */
const enters = (start: Point, end: Point, box: Box): boolean =>
  boxesOverlap(box, {
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    w: Math.abs(start.x - end.x),
    h: Math.abs(start.y - end.y),
  });

/**
 * Every violated property of a line between two boxes, described: it runs from the edge of one to
 * the edge of the other, straight or at right angles, outside every box of `solid`.
 */
export function lineProblems(
  points: readonly Point[],
  { from, to, solid }: { from: Box; to: Box; solid: readonly Box[] },
): string[] {
  const out: string[] = [];
  const [first, last] = [points[0], points.at(-1)];
  if (first === undefined || last === undefined) {
    return ['no points'];
  }
  if (!onBorder(first, from)) {
    out.push(`starts at ${text(first)}, off its box`);
  }
  if (!onBorder(last, to)) {
    out.push(`ends at ${text(last)}, off its box`);
  }
  for (const [start, end] of adjacentPairs(points)) {
    if (start.x !== end.x && start.y !== end.y) {
      out.push(`diagonal from ${text(start)} to ${text(end)}`);
    }
    for (const box of solid.filter((other) => enters(start, end, other))) {
      out.push(`${text(start)} to ${text(end)} crosses the box at ${text(box)}`);
    }
  }
  return out;
}

/** Every violated property, described; empty when the drawing is sound. */
export function geometryProblems(
  geometry: AtlasGeometry,
  links: readonly { id: string; src: string; dst: string }[],
): string[] {
  const out: string[] = [];
  const nodesByKey = new Map(geometry.nodes.map((n) => [n.key, n]));
  const ancestors = (key: string): string[] => {
    const chain: string[] = [];
    let at = nodesByKey.get(key)?.parent;
    while (at !== undefined) {
      chain.push(at);
      at = nodesByKey.get(at)?.parent;
    }
    return chain;
  };

  // Nodes: no overlaps except a member inside its own containers; members below the header.
  geometry.nodes.forEach((placedNode, i) => {
    for (const laterNode of geometry.nodes.slice(i + 1)) {
      if (
        ancestors(placedNode.key).includes(laterNode.key) ||
        ancestors(laterNode.key).includes(placedNode.key)
      ) {
        continue;
      }
      if (boxesOverlap(placedNode.box, laterNode.box)) {
        out.push(`node ${placedNode.key} overlaps ${laterNode.key}`);
      }
    }
    if (placedNode.parent !== undefined) {
      const parentNode = nodesByKey.get(placedNode.parent);
      if (parentNode === undefined || !inside(placedNode.box, parentNode.box)) {
        out.push(`member ${placedNode.key} outside ${placedNode.parent}`);
      }
      if (parentNode?.label !== undefined && boxesOverlap(placedNode.box, parentNode.label)) {
        out.push(`member ${placedNode.key} overlaps ${placedNode.parent}'s header`);
      }
    }
    if (placedNode.box.x < -EPS || placedNode.box.y < -EPS) {
      out.push(`node ${placedNode.key} at negative position`);
    }
    if (
      placedNode.box.x + placedNode.box.w > geometry.width + EPS ||
      placedNode.box.y + placedNode.box.h > geometry.height + EPS
    ) {
      out.push(`node ${placedNode.key} beyond the drawing`);
    }
  });
  if (geometry.frame !== undefined) {
    for (const placedNode of geometry.nodes) {
      if (placedNode.side && boxesOverlap(placedNode.box, geometry.frame)) {
        out.push(`stub ${placedNode.key} inside the frame`);
      }
      if (
        !placedNode.side &&
        placedNode.parent === undefined &&
        !inside(placedNode.box, geometry.frame)
      ) {
        out.push(`node ${placedNode.key} outside the frame`);
      }
    }
  }

  // Edges: one per link, orthogonal, from one end's border to the other's.
  const drawn = new Map(geometry.edges.map((e) => [e.id, e]));
  for (const link of links) {
    const src = nodesByKey.get(link.src);
    const dst = nodesByKey.get(link.dst);
    if (src === undefined || dst === undefined) {
      continue;
    }
    const edge = drawn.get(link.id);
    if (edge === undefined) {
      out.push(`link ${link.id} not drawn`);
      continue;
    }
    const first = edge.points[0];
    const last = edge.points.at(-1);
    if (first === undefined || last === undefined) {
      out.push(`edge ${link.id} empty`);
      continue;
    }
    if (!onBorder(first, src.box)) {
      out.push(`edge ${link.id} starts off ${link.src}`);
    }
    if (!onBorder(last, dst.box)) {
      out.push(`edge ${link.id} ends off ${link.dst}`);
    }
    for (const [prevPoint, nextPoint] of adjacentPairs(edge.points)) {
      if (Math.abs(prevPoint.x - nextPoint.x) > EPS && Math.abs(prevPoint.y - nextPoint.y) > EPS) {
        out.push(`edge ${link.id} has a diagonal`);
      }
    }
  }
  return out;
}
