// Test support for the atlas layout: the geometric properties every drawing must hold. Not
// imported by app code.

import type { Graph } from '../ael/graph';
import type { Box, Point } from '../diagrams/geometry';
import { boxesOverlap } from '../diagrams/testing';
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

/** On `b`'s border, or within a hair of it. */
const onBorder = (p: Point, b: Box) => {
  const inX = p.x >= b.x - EPS && p.x <= b.x + b.w + EPS;
  const inY = p.y >= b.y - EPS && p.y <= b.y + b.h + EPS;
  const atX = Math.abs(p.x - b.x) < EPS || Math.abs(p.x - (b.x + b.w)) < EPS;
  const atY = Math.abs(p.y - b.y) < EPS || Math.abs(p.y - (b.y + b.h)) < EPS;
  return (inX && atY) || (inY && atX);
};

/** Every violated property, described; empty when the drawing is sound. */
export function geometryProblems(
  g: AtlasGeometry,
  links: readonly { id: string; src: string; dst: string }[],
): string[] {
  const out: string[] = [];
  const byKey = new Map(g.nodes.map((n) => [n.key, n]));
  const ancestors = (key: string): string[] => {
    const chain: string[] = [];
    let at = byKey.get(key)?.parent;
    while (at !== undefined) {
      chain.push(at);
      at = byKey.get(at)?.parent;
    }
    return chain;
  };

  // Nodes: no overlaps except a member inside its own containers; members below the header.
  g.nodes.forEach((a, i) => {
    for (const b of g.nodes.slice(i + 1)) {
      if (ancestors(a.key).includes(b.key) || ancestors(b.key).includes(a.key)) {
        continue;
      }
      if (boxesOverlap(a.box, b.box)) {
        out.push(`node ${a.key} overlaps ${b.key}`);
      }
    }
    if (a.parent !== undefined) {
      const p = byKey.get(a.parent);
      if (p === undefined || !inside(a.box, p.box)) {
        out.push(`member ${a.key} outside ${a.parent}`);
      }
      if (p?.label !== undefined && boxesOverlap(a.box, p.label)) {
        out.push(`member ${a.key} overlaps ${a.parent}'s header`);
      }
    }
    if (a.box.x < -EPS || a.box.y < -EPS) {
      out.push(`node ${a.key} at negative position`);
    }
    if (a.box.x + a.box.w > g.width + EPS || a.box.y + a.box.h > g.height + EPS) {
      out.push(`node ${a.key} beyond the drawing`);
    }
  });
  if (g.frame !== undefined) {
    for (const n of g.nodes) {
      if (n.side && boxesOverlap(n.box, g.frame)) {
        out.push(`stub ${n.key} inside the frame`);
      }
      if (!n.side && n.parent === undefined && !inside(n.box, g.frame)) {
        out.push(`node ${n.key} outside the frame`);
      }
    }
  }

  // Edges: one per link, orthogonal, from one end's border to the other's.
  const drawn = new Map(g.edges.map((e) => [e.id, e]));
  for (const l of links) {
    const src = byKey.get(l.src);
    const dst = byKey.get(l.dst);
    if (src === undefined || dst === undefined) {
      continue;
    }
    const e = drawn.get(l.id);
    if (e === undefined) {
      out.push(`link ${l.id} not drawn`);
      continue;
    }
    const first = e.points[0];
    const last = e.points.at(-1);
    if (first === undefined || last === undefined) {
      out.push(`edge ${l.id} empty`);
      continue;
    }
    if (!onBorder(first, src.box)) {
      out.push(`edge ${l.id} starts off ${l.src}`);
    }
    if (!onBorder(last, dst.box)) {
      out.push(`edge ${l.id} ends off ${l.dst}`);
    }
    for (let i = 1; i < e.points.length; i++) {
      const p = e.points[i - 1] as Point;
      const q = e.points[i] as Point;
      if (Math.abs(p.x - q.x) > EPS && Math.abs(p.y - q.y) > EPS) {
        out.push(`edge ${l.id} has a diagonal`);
      }
    }
  }
  return out;
}
