import { describe, expect, it } from 'vitest';
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs } from '../diagrams/geometry';
import type { AtlasGeometry, PlacedNode } from './elk';
import { impliedLines } from './impliedLines';
import { clickBox } from './nodeStyle';
import { lineProblems } from './testing';

const card = (key: string, box: Box): PlacedNode => ({ key, box, side: false });

const container = (key: string, box: Box, label: Box): PlacedNode => ({
  key,
  box,
  label,
  side: false,
});

function hasCollinearOverlap(first: readonly Point[], second: readonly Point[]): boolean {
  for (const [startA, endA] of adjacentPairs(first)) {
    for (const [startB, endB] of adjacentPairs(second)) {
      if (startA.x === endA.x && startB.x === endB.x && Math.abs(startA.x - startB.x) < 1) {
        const overlap =
          Math.min(Math.max(startA.y, endA.y), Math.max(startB.y, endB.y)) -
          Math.max(Math.min(startA.y, endA.y), Math.min(startB.y, endB.y));
        if (overlap > 0.5) {
          return true;
        }
      }
      if (startA.y === endA.y && startB.y === endB.y && Math.abs(startA.y - startB.y) < 1) {
        const overlap =
          Math.min(Math.max(startA.x, endA.x), Math.max(startB.x, endB.x)) -
          Math.max(Math.min(startA.x, endA.x), Math.min(startB.x, endB.x));
        if (overlap > 0.5) {
          return true;
        }
      }
    }
  }
  return false;
}

describe('impliedLines', () => {
  it('routes cleanly around an obstacle placed directly between source and target', () => {
    const srcBox: Box = { x: 100, y: 20, w: 120, h: 40 };
    const blockerBox: Box = { x: 100, y: 110, w: 120, h: 40 };
    const dstBox: Box = { x: 100, y: 200, w: 120, h: 40 };
    const geometry: AtlasGeometry = {
      width: 340,
      height: 260,
      nodes: [card('a', srcBox), card('b', blockerBox), card('c', dstBox)],
      edges: [],
    };
    const routes = impliedLines(geometry, [{ id: 'a->c', src: 'a', dst: 'c' }]);
    const points = routes.get('a->c');
    expect.assert(points !== undefined, 'route exists');
    expect(
      lineProblems(points, { from: srcBox, to: dstBox, solid: [srcBox, blockerBox, dstBox] }),
    ).toEqual([]);
    expect(points.length).toBeGreaterThan(2);
  });

  it('keeps an implied line off a resting edge when there is room beside it', () => {
    const srcBox: Box = { x: 100, y: 20, w: 120, h: 40 };
    const dstBox: Box = { x: 100, y: 160, w: 120, h: 40 };
    const restingPoints: Point[] = [
      { x: 160, y: 60 },
      { x: 160, y: 160 },
    ];
    const geometry: AtlasGeometry = {
      width: 340,
      height: 220,
      nodes: [card('a', srcBox), card('b', dstBox)],
      edges: [{ id: 'resting', points: restingPoints }],
    };
    const routes = impliedLines(geometry, [{ id: 'implied', src: 'a', dst: 'b' }]);
    const points = routes.get('implied');
    expect.assert(points !== undefined, 'route exists');
    expect(lineProblems(points, { from: srcBox, to: dstBox, solid: [srcBox, dstBox] })).toEqual([]);
    expect(hasCollinearOverlap(points, restingPoints)).toBe(false);
  });

  it('separates multiple implied lines leaving the same box onto parallel tracks', () => {
    const srcBox: Box = { x: 100, y: 20, w: 140, h: 40 };
    const dstA: Box = { x: 40, y: 160, w: 120, h: 40 };
    const dstB: Box = { x: 180, y: 160, w: 120, h: 40 };
    const geometry: AtlasGeometry = {
      width: 340,
      height: 220,
      nodes: [card('src', srcBox), card('dstA', dstA), card('dstB', dstB)],
      edges: [],
    };
    const routes = impliedLines(geometry, [
      { id: 'l1', src: 'src', dst: 'dstA' },
      { id: 'l2', src: 'src', dst: 'dstB' },
    ]);
    const first = routes.get('l1');
    const second = routes.get('l2');
    expect.assert(first !== undefined && second !== undefined, 'both routes exist');
    const solid = [srcBox, dstA, dstB];
    expect(lineProblems(first, { from: srcBox, to: dstA, solid })).toEqual([]);
    expect(lineProblems(second, { from: srcBox, to: dstB, solid })).toEqual([]);
    expect(hasCollinearOverlap(first, second)).toBe(false);
  });

  it('threads narrow gaps smaller than 2 * CLEAR and routes around touching boxes', () => {
    // Two wide blockers leave only a 4px vertical slit at x in [158, 162].
    const srcBox: Box = { x: 100, y: 20, w: 120, h: 40 };
    const leftWall: Box = { x: 20, y: 100, w: 138, h: 40 };
    const rightWall: Box = { x: 162, y: 100, w: 138, h: 40 };
    const dstBox: Box = { x: 100, y: 180, w: 120, h: 40 };
    const narrowGeometry: AtlasGeometry = {
      width: 320,
      height: 240,
      nodes: [
        card('src', srcBox),
        card('left', leftWall),
        card('right', rightWall),
        card('dst', dstBox),
      ],
      edges: [],
    };
    const narrowRoutes = impliedLines(narrowGeometry, [{ id: 'slit', src: 'src', dst: 'dst' }]);
    const slitPoints = narrowRoutes.get('slit');
    expect.assert(slitPoints !== undefined, 'narrow gap route exists');
    expect(
      lineProblems(slitPoints, {
        from: srcBox,
        to: dstBox,
        solid: [srcBox, leftWall, rightWall, dstBox],
      }),
    ).toEqual([]);

    // Touching boxes (0px gap): must still route cleanly around the outside.
    const upper: Box = { x: 100, y: 40, w: 120, h: 40 };
    const lower: Box = { x: 100, y: 80, w: 120, h: 40 };
    const touchingGeometry: AtlasGeometry = {
      width: 320,
      height: 160,
      nodes: [card('upper', upper), card('lower', lower)],
      edges: [],
    };
    const touchingRoutes = impliedLines(touchingGeometry, [
      { id: 'touch', src: 'upper', dst: 'lower' },
    ]);
    const touchPoints = touchingRoutes.get('touch');
    expect.assert(touchPoints !== undefined, 'touching route exists');
    expect(lineProblems(touchPoints, { from: upper, to: lower, solid: [upper, lower] })).toEqual(
      [],
    );
  });

  it('ends on an open container title and avoids titles while crossing into the frame', () => {
    const outerTitle: Box = { x: 30, y: 20, w: 110, h: 28 };
    const outerFrame: Box = { x: 20, y: 34, w: 280, h: 200 };
    const memberBox: Box = { x: 60, y: 120, w: 120, h: 40 };
    const peerBox: Box = { x: 360, y: 120, w: 120, h: 40 };
    const nodes = [
      container('group', outerFrame, outerTitle),
      { ...card('member', memberBox), parent: 'group' },
      card('peer', peerBox),
    ];
    const geometry: AtlasGeometry = { width: 500, height: 260, nodes, edges: [] };
    const routes = impliedLines(geometry, [
      { id: 'peer->group', src: 'peer', dst: 'group' },
      { id: 'peer->member', src: 'peer', dst: 'member' },
    ]);
    const solid = nodes.map(clickBox);
    const toTitle = routes.get('peer->group');
    const toMember = routes.get('peer->member');
    expect.assert(toTitle !== undefined && toMember !== undefined, 'both routes exist');
    expect(lineProblems(toTitle, { from: peerBox, to: outerTitle, solid })).toEqual([]);
    expect(lineProblems(toMember, { from: peerBox, to: memberBox, solid })).toEqual([]);
  });

  it('is deterministic and handles empty or unresolved links', () => {
    const boxA: Box = { x: 20, y: 20, w: 100, h: 40 };
    const boxB: Box = { x: 200, y: 120, w: 100, h: 40 };
    const geometry: AtlasGeometry = {
      width: 340,
      height: 180,
      nodes: [card('a', boxA), card('b', boxB)],
      edges: [],
    };
    expect(impliedLines(geometry, []).size).toBe(0);
    expect(impliedLines(geometry, [{ id: 'missing', src: 'a', dst: 'unknown' }]).size).toBe(0);
    const first = impliedLines(geometry, [{ id: 'a->b', src: 'a', dst: 'b' }]);
    const second = impliedLines(geometry, [{ id: 'a->b', src: 'a', dst: 'b' }]);
    expect(first.get('a->b')).toEqual(second.get('a->b'));
  });
});
