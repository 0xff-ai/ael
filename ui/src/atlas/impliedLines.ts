// The lines of a lit box that the layout left out, because a longer path implies them. An
// orthogonal visibility-grid router places them around the boxes and titles the layout placed, so
// nothing moves.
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

/** Strict interior tolerance for hard obstacle blocking (10x tighter than `boxesOverlap`). */
const TOUCH_EPS = 1e-3;
/** Merge tolerance for coincident endpoint borders. */
const BORDER_DEDUP = 1e-4;
/** Smallest narrow gap that receives an explicit centerline track. */
const MIN_GAP = 0.02;
/** Merge spacing for non-border corridor tracks so the grid stays compact. */
const CORRIDOR_DEDUP = 2;

const PROXIMITY_PER_PX = 14;
const GRAZE_PER_PX = 40;
const OVERLAP_BASE = 120;
const OVERLAP_PER_PX = 80;
const NEAR_EDGE_PER_PX = 12;
const CROSSING_COST = 25;

// Direction encoding: opposite = dir ^ 1, axis = dir >> 1 (0 horizontal, 1 vertical).
const DIR_RIGHT = 0;
const DIR_LEFT = 1;
const DIR_DOWN = 2;
const DIR_UP = 3;
type Dir = typeof DIR_RIGHT | typeof DIR_LEFT | typeof DIR_DOWN | typeof DIR_UP;

interface Segment {
  fixed: number;
  start: number;
  end: number;
}

interface Pin {
  xi: number;
  yi: number;
  dir: Dir;
  penalty: number;
}

interface ResolvedLink {
  link: LayoutLink;
  from: Box;
  to: Box;
  span: number;
}

interface Grid {
  xs: number[];
  ys: number[];
  nx: number;
  ny: number;
  hBlocked: Uint8Array;
  vBlocked: Uint8Array;
  hCost: Float32Array;
  vCost: Float32Array;
}

interface SearchScratch {
  dist: Float32Array;
  parent: Int32Array;
  seen: Uint32Array;
  stamp: number;
  heapF: number[];
  heapState: number[];
  heapSize: number;
}

const overlapLength = (startA: number, endA: number, startB: number, endB: number): number =>
  Math.max(0, Math.min(endA, endB) - Math.max(startA, startB));

const distanceToBox = (x: number, y: number, box: Box): number =>
  Math.max(box.x - x, x - (box.x + box.w), 0) + Math.max(box.y - y, y - (box.y + box.h), 0);

const boxCenterSpan = (from: Box, to: Box): number =>
  Math.abs(from.x + from.w / 2 - (to.x + to.w / 2)) +
  Math.abs(from.y + from.h / 2 - (to.y + to.h / 2));

function lowerBound(sorted: readonly number[], target: number): number {
  let low = 0;
  let high = sorted.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if ((sorted[mid] ?? 0) < target) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

function hasCloseCoord(sorted: readonly number[], target: number, eps: number): boolean {
  const index = lowerBound(sorted, target);
  const at = sorted[index];
  const prev = index > 0 ? sorted[index - 1] : undefined;
  return (
    (at !== undefined && Math.abs(at - target) < eps) ||
    (prev !== undefined && Math.abs(prev - target) < eps)
  );
}

function findNearestIndex(sorted: readonly number[], target: number): number {
  const index = Math.min(lowerBound(sorted, target), sorted.length - 1);
  if (index <= 0) {
    return 0;
  }
  const upper = sorted[index] ?? target;
  const lower = sorted[index - 1] ?? target;
  return Math.abs(lower - target) <= Math.abs(upper - target) ? index - 1 : index;
}

function dedupSorted(raw: readonly number[], eps: number): number[] {
  const sorted = raw.toSorted((left, right) => left - right);
  const kept: number[] = [];
  for (const value of sorted) {
    const previous = kept.at(-1);
    if (previous === undefined || value - previous >= eps) {
      kept.push(value);
    }
  }
  return kept;
}

function extractRestingSegments(edges: AtlasGeometry['edges']): {
  horiz: Segment[];
  vert: Segment[];
} {
  const horiz: Segment[] = [];
  const vert: Segment[] = [];
  for (const edge of edges) {
    for (const [start, end] of adjacentPairs(edge.points)) {
      if (Math.abs(start.y - end.y) < TOUCH_EPS && Math.abs(start.x - end.x) >= TOUCH_EPS) {
        horiz.push({
          fixed: (start.y + end.y) / 2,
          start: Math.min(start.x, end.x),
          end: Math.max(start.x, end.x),
        });
      } else if (Math.abs(start.x - end.x) < TOUCH_EPS && Math.abs(start.y - end.y) >= TOUCH_EPS) {
        vert.push({
          fixed: (start.x + end.x) / 2,
          start: Math.min(start.y, end.y),
          end: Math.max(start.y, end.y),
        });
      }
    }
  }
  return { horiz, vert };
}

function pinCandidates(origin: number, length: number, degree: number): number[] {
  const center = origin + length / 2;
  const inset = Math.min(APART, length / 4);
  const minCoord = origin + inset;
  const maxCoord = origin + length - inset;
  const slots = Math.min(Math.max(1, Math.ceil(degree / 2) + 1), 6);
  const coords = [center];
  for (let slot = 1; slot <= slots; slot++) {
    const low = center - slot * APART;
    const high = center + slot * APART;
    if (low >= minCoord - TOUCH_EPS) {
      coords.push(low);
    }
    if (high <= maxCoord + TOUCH_EPS) {
      coords.push(high);
    }
  }
  return coords;
}

function buildAxis(
  endpointBordersRaw: readonly number[],
  allBordersRaw: readonly number[],
  pinExtras: readonly number[],
  corridorRaw: readonly number[],
): number[] {
  const endpointBorders = dedupSorted(endpointBordersRaw, BORDER_DEDUP);
  const allBorders = dedupSorted(allBordersRaw, BORDER_DEDUP);
  const priority = [...endpointBorders];
  for (let index = 0; index + 1 < allBorders.length; index++) {
    const current = allBorders[index] ?? 0;
    const next = allBorders[index + 1] ?? current;
    const gap = next - current;
    if (gap >= MIN_GAP && gap < 2 * CLEAR) {
      priority.push((current + next) / 2);
    }
  }
  const prioritySorted = dedupSorted(priority, 0.01);
  const withPins = [...prioritySorted];
  for (const coord of dedupSorted(pinExtras, 0.05)) {
    if (!hasCloseCoord(prioritySorted, coord, 0.05)) {
      withPins.push(coord);
    }
  }
  const base = dedupSorted(withPins, BORDER_DEDUP);
  const finalCoords = [...base];
  for (const coord of dedupSorted(corridorRaw, CORRIDOR_DEDUP)) {
    if (!hasCloseCoord(base, coord, CORRIDOR_DEDUP)) {
      finalCoords.push(coord);
    }
  }
  return dedupSorted(finalCoords, BORDER_DEDUP);
}

function buildGridAxes(
  solid: readonly Box[],
  resolved: readonly ResolvedLink[],
  resting: { horiz: readonly Segment[]; vert: readonly Segment[] },
  degrees: ReadonlyMap<string, number>,
): { xs: number[]; ys: number[] } {
  const xAllBorders: number[] = [];
  const yAllBorders: number[] = [];
  const xEndpointBorders: number[] = [];
  const yEndpointBorders: number[] = [];
  const xCorridors: number[] = [];
  const yCorridors: number[] = [];
  let minX = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;

  for (const box of solid) {
    const right = box.x + box.w;
    const bottom = box.y + box.h;
    minX = Math.min(minX, box.x);
    maxX = Math.max(maxX, right);
    minY = Math.min(minY, box.y);
    maxY = Math.max(maxY, bottom);
    xAllBorders.push(box.x, right);
    yAllBorders.push(box.y, bottom);
    xCorridors.push(box.x - CLEAR, right + CLEAR);
    yCorridors.push(box.y - CLEAR, bottom + CLEAR);
  }
  xCorridors.push(
    minX - 2 * CLEAR,
    minX - 2 * CLEAR - APART,
    maxX + 2 * CLEAR,
    maxX + 2 * CLEAR + APART,
  );
  yCorridors.push(
    minY - 2 * CLEAR,
    minY - 2 * CLEAR - APART,
    maxY + 2 * CLEAR,
    maxY + 2 * CLEAR + APART,
  );
  for (const seg of resting.vert) {
    xCorridors.push(seg.fixed - APART, seg.fixed + APART);
  }
  for (const seg of resting.horiz) {
    yCorridors.push(seg.fixed - APART, seg.fixed + APART);
  }

  const xPins: number[] = [];
  const yPins: number[] = [];
  const seenKeys = new Set<string>();
  const addEndpoint = (key: string, box: Box) => {
    if (seenKeys.has(key)) {
      return;
    }
    seenKeys.add(key);
    xEndpointBorders.push(box.x, box.x + box.w);
    yEndpointBorders.push(box.y, box.y + box.h);
    const deg = degrees.get(key) ?? 1;
    xPins.push(...pinCandidates(box.x, box.w, deg));
    yPins.push(...pinCandidates(box.y, box.h, deg));
  };
  for (const { link, from, to } of resolved) {
    addEndpoint(link.src, from);
    addEndpoint(link.dst, to);
    const overlapX = overlapLength(from.x, from.x + from.w, to.x, to.x + to.w);
    if (overlapX >= 2) {
      xPins.push((Math.max(from.x, to.x) + Math.min(from.x + from.w, to.x + to.w)) / 2);
    }
    const overlapY = overlapLength(from.y, from.y + from.h, to.y, to.y + to.h);
    if (overlapY >= 2) {
      yPins.push((Math.max(from.y, to.y) + Math.min(from.y + from.h, to.y + to.h)) / 2);
    }
  }

  return {
    xs: buildAxis(xEndpointBorders, xAllBorders, xPins, xCorridors),
    ys: buildAxis(yEndpointBorders, yAllBorders, yPins, yCorridors),
  };
}

function edgeOverlapPenalty(overlap: number, distance: number): number {
  if (distance < 1.5) {
    return OVERLAP_BASE + overlap * OVERLAP_PER_PX;
  }
  return overlap * NEAR_EDGE_PER_PX * (1 - distance / APART);
}

function fillHorizontalCosts(
  grid: Grid,
  solid: readonly Box[],
  resting: { horiz: readonly Segment[]; vert: readonly Segment[] },
): void {
  const { xs, ys, nx, ny, hBlocked, hCost } = grid;
  for (let yi = 0; yi < ny; yi++) {
    const y = ys[yi] ?? 0;
    const blockingBoxes = solid.filter(
      (box) => y > box.y + TOUCH_EPS && y < box.y + box.h - TOUCH_EPS,
    );
    const nearBoxes = solid.filter((box) => y >= box.y - CLEAR && y <= box.y + box.h + CLEAR);
    const nearHoriz = resting.horiz.filter((seg) => Math.abs(y - seg.fixed) < APART - 0.01);
    const crossVert = resting.vert.filter(
      (seg) => y > seg.start + TOUCH_EPS && y < seg.end - TOUCH_EPS,
    );
    const rowOffset = yi * nx;

    for (let xi = 0; xi + 1 < nx; xi++) {
      const x1 = xs[xi] ?? 0;
      const x2 = xs[xi + 1] ?? x1;
      const cell = rowOffset + xi;
      let blocked = false;
      for (const box of blockingBoxes) {
        if (x1 < box.x + box.w - TOUCH_EPS && x2 > box.x + TOUCH_EPS) {
          blocked = true;
          break;
        }
      }
      if (blocked) {
        hBlocked[cell] = 1;
        continue;
      }
      let cost = x2 - x1;
      for (const box of nearBoxes) {
        const overlap = overlapLength(x1, x2, box.x, box.x + box.w);
        if (overlap <= 0) {
          continue;
        }
        const dist = Math.max(box.y - y, y - (box.y + box.h), 0);
        if (dist < CLEAR - 0.01) {
          cost += overlap * PROXIMITY_PER_PX * (1 - dist / CLEAR);
          if (dist < 0.5) {
            cost += overlap * GRAZE_PER_PX;
          }
        }
      }
      for (const seg of nearHoriz) {
        const overlap = overlapLength(x1, x2, seg.start, seg.end);
        if (overlap > 0) {
          cost += edgeOverlapPenalty(overlap, Math.abs(y - seg.fixed));
        }
      }
      for (const seg of crossVert) {
        if (seg.fixed > x1 + TOUCH_EPS && seg.fixed < x2 - TOUCH_EPS) {
          cost += CROSSING_COST;
        } else if (Math.abs(seg.fixed - x1) <= TOUCH_EPS || Math.abs(seg.fixed - x2) <= TOUCH_EPS) {
          cost += CROSSING_COST / 2;
        }
      }
      hCost[cell] = cost;
    }
  }
}

function fillVerticalCosts(
  grid: Grid,
  solid: readonly Box[],
  resting: { horiz: readonly Segment[]; vert: readonly Segment[] },
): void {
  const { xs, ys, nx, ny, vBlocked, vCost } = grid;
  for (let xi = 0; xi < nx; xi++) {
    const x = xs[xi] ?? 0;
    const blockingBoxes = solid.filter(
      (box) => x > box.x + TOUCH_EPS && x < box.x + box.w - TOUCH_EPS,
    );
    const nearBoxes = solid.filter((box) => x >= box.x - CLEAR && x <= box.x + box.w + CLEAR);
    const nearVert = resting.vert.filter((seg) => Math.abs(x - seg.fixed) < APART - 0.01);
    const crossHoriz = resting.horiz.filter(
      (seg) => x > seg.start + TOUCH_EPS && x < seg.end - TOUCH_EPS,
    );

    for (let yi = 0; yi + 1 < ny; yi++) {
      const y1 = ys[yi] ?? 0;
      const y2 = ys[yi + 1] ?? y1;
      const cell = yi * nx + xi;
      let blocked = false;
      for (const box of blockingBoxes) {
        if (y1 < box.y + box.h - TOUCH_EPS && y2 > box.y + TOUCH_EPS) {
          blocked = true;
          break;
        }
      }
      if (blocked) {
        vBlocked[cell] = 1;
        continue;
      }
      let cost = y2 - y1;
      for (const box of nearBoxes) {
        const overlap = overlapLength(y1, y2, box.y, box.y + box.h);
        if (overlap <= 0) {
          continue;
        }
        const dist = Math.max(box.x - x, x - (box.x + box.w), 0);
        if (dist < CLEAR - 0.01) {
          cost += overlap * PROXIMITY_PER_PX * (1 - dist / CLEAR);
          if (dist < 0.5) {
            cost += overlap * GRAZE_PER_PX;
          }
        }
      }
      for (const seg of nearVert) {
        const overlap = overlapLength(y1, y2, seg.start, seg.end);
        if (overlap > 0) {
          cost += edgeOverlapPenalty(overlap, Math.abs(x - seg.fixed));
        }
      }
      for (const seg of crossHoriz) {
        if (seg.fixed > y1 + TOUCH_EPS && seg.fixed < y2 - TOUCH_EPS) {
          cost += CROSSING_COST;
        } else if (Math.abs(seg.fixed - y1) <= TOUCH_EPS || Math.abs(seg.fixed - y2) <= TOUCH_EPS) {
          cost += CROSSING_COST / 2;
        }
      }
      vCost[cell] = cost;
    }
  }
}

function buildGrid(
  solid: readonly Box[],
  resolved: readonly ResolvedLink[],
  resting: { horiz: readonly Segment[]; vert: readonly Segment[] },
  degrees: ReadonlyMap<string, number>,
): Grid {
  const { xs, ys } = buildGridAxes(solid, resolved, resting, degrees);
  const nx = xs.length;
  const ny = ys.length;
  const size = nx * ny;
  const grid: Grid = {
    xs,
    ys,
    nx,
    ny,
    hBlocked: new Uint8Array(size),
    vBlocked: new Uint8Array(size),
    hCost: new Float32Array(size),
    vCost: new Float32Array(size),
  };
  fillHorizontalCosts(grid, solid, resting);
  fillVerticalCosts(grid, solid, resting);
  return grid;
}

function boxPins(
  box: Box,
  other: Box,
  xs: readonly number[],
  ys: readonly number[],
  degree: number,
  isSource: boolean,
): Pin[] {
  const byKey = new Map<string, Pin>();
  const add = (xi: number, yi: number, dir: Dir, penalty: number) => {
    const key = `${xi},${yi},${dir}`;
    const existing = byKey.get(key);
    if (existing === undefined || penalty < existing.penalty) {
      byKey.set(key, { xi, yi, dir, penalty });
    }
  };
  const topYi = findNearestIndex(ys, box.y);
  const bottomYi = findNearestIndex(ys, box.y + box.h);
  const leftXi = findNearestIndex(xs, box.x);
  const rightXi = findNearestIndex(xs, box.x + box.w);

  const topDir: Dir = isSource ? DIR_UP : DIR_DOWN;
  const bottomDir: Dir = isSource ? DIR_DOWN : DIR_UP;
  const leftDir: Dir = isSource ? DIR_LEFT : DIR_RIGHT;
  const rightDir: Dir = isSource ? DIR_RIGHT : DIR_LEFT;

  const xCenter = box.x + box.w / 2;
  for (const coord of pinCandidates(box.x, box.w, degree)) {
    const xi = findNearestIndex(xs, coord);
    const xVal = xs[xi] ?? coord;
    if (xVal >= box.x - TOUCH_EPS && xVal <= box.x + box.w + TOUCH_EPS) {
      const penalty = (Math.abs(coord - xCenter) / APART) * 2;
      add(xi, topYi, topDir, penalty);
      add(xi, bottomYi, bottomDir, penalty);
    }
  }
  const overlapX = overlapLength(box.x, box.x + box.w, other.x, other.x + other.w);
  if (overlapX >= 2) {
    const midX = (Math.max(box.x, other.x) + Math.min(box.x + box.w, other.x + other.w)) / 2;
    const xi = findNearestIndex(xs, midX);
    const xVal = xs[xi] ?? midX;
    if (xVal >= box.x - TOUCH_EPS && xVal <= box.x + box.w + TOUCH_EPS) {
      add(xi, topYi, topDir, 0.5);
      add(xi, bottomYi, bottomDir, 0.5);
    }
  }

  const yCenter = box.y + box.h / 2;
  for (const coord of pinCandidates(box.y, box.h, degree)) {
    const yi = findNearestIndex(ys, coord);
    const yVal = ys[yi] ?? coord;
    if (yVal >= box.y - TOUCH_EPS && yVal <= box.y + box.h + TOUCH_EPS) {
      const penalty = (Math.abs(coord - yCenter) / APART) * 2;
      add(leftXi, yi, leftDir, penalty);
      add(rightXi, yi, rightDir, penalty);
    }
  }
  const overlapY = overlapLength(box.y, box.y + box.h, other.y, other.y + other.h);
  if (overlapY >= 2) {
    const midY = (Math.max(box.y, other.y) + Math.min(box.y + box.h, other.y + other.h)) / 2;
    const yi = findNearestIndex(ys, midY);
    const yVal = ys[yi] ?? midY;
    if (yVal >= box.y - TOUCH_EPS && yVal <= box.y + box.h + TOUCH_EPS) {
      add(leftXi, yi, leftDir, 0.5);
      add(rightXi, yi, rightDir, 0.5);
    }
  }

  return [...byKey.values()];
}

function allBorderPins(
  box: Box,
  xs: readonly number[],
  ys: readonly number[],
  isSource: boolean,
): Pin[] {
  const pins: Pin[] = [];
  const topYi = findNearestIndex(ys, box.y);
  const bottomYi = findNearestIndex(ys, box.y + box.h);
  const leftXi = findNearestIndex(xs, box.x);
  const rightXi = findNearestIndex(xs, box.x + box.w);
  const topDir: Dir = isSource ? DIR_UP : DIR_DOWN;
  const bottomDir: Dir = isSource ? DIR_DOWN : DIR_UP;
  const leftDir: Dir = isSource ? DIR_LEFT : DIR_RIGHT;
  const rightDir: Dir = isSource ? DIR_RIGHT : DIR_LEFT;

  for (let xi = leftXi; xi <= rightXi; xi++) {
    pins.push({ xi, yi: topYi, dir: topDir, penalty: 0 });
    pins.push({ xi, yi: bottomYi, dir: bottomDir, penalty: 0 });
  }
  for (let yi = topYi; yi <= bottomYi; yi++) {
    pins.push({ xi: leftXi, yi, dir: leftDir, penalty: 0 });
    pins.push({ xi: rightXi, yi, dir: rightDir, penalty: 0 });
  }
  return pins;
}

function createScratch(stateCount: number): SearchScratch {
  return {
    dist: new Float32Array(stateCount),
    parent: new Int32Array(stateCount),
    seen: new Uint32Array(stateCount),
    stamp: 0,
    heapF: [],
    heapState: [],
    heapSize: 0,
  };
}

function heapPush(scratch: SearchScratch, score: number, state: number): void {
  let index = scratch.heapSize;
  scratch.heapSize = index + 1;
  while (index > 0) {
    const parent = (index - 1) >> 1;
    const parentScore = scratch.heapF[parent] ?? 0;
    if (parentScore <= score) {
      break;
    }
    scratch.heapF[index] = parentScore;
    scratch.heapState[index] = scratch.heapState[parent] ?? 0;
    index = parent;
  }
  scratch.heapF[index] = score;
  scratch.heapState[index] = state;
}

function heapPopState(scratch: SearchScratch): number {
  const topState = scratch.heapState[0] ?? 0;
  const lastIndex = scratch.heapSize - 1;
  scratch.heapSize = lastIndex;
  if (lastIndex > 0) {
    const lastScore = scratch.heapF[lastIndex] ?? 0;
    const lastState = scratch.heapState[lastIndex] ?? 0;
    let index = 0;
    while (true) {
      const left = index * 2 + 1;
      if (left >= lastIndex) {
        break;
      }
      const right = left + 1;
      let smallest = left;
      if (right < lastIndex && (scratch.heapF[right] ?? 0) < (scratch.heapF[left] ?? 0)) {
        smallest = right;
      }
      const smallestScore = scratch.heapF[smallest] ?? 0;
      if (lastScore <= smallestScore) {
        break;
      }
      scratch.heapF[index] = smallestScore;
      scratch.heapState[index] = scratch.heapState[smallest] ?? 0;
      index = smallest;
    }
    scratch.heapF[index] = lastScore;
    scratch.heapState[index] = lastState;
  }
  return topState;
}

function simplifyOrthogonal(raw: readonly Point[]): Point[] {
  const exact: Point[] = [];
  for (const point of raw) {
    const last = exact.at(-1);
    if (last !== undefined && last.x === point.x && last.y === point.y) {
      continue;
    }
    const before = exact.at(-2);
    if (
      before !== undefined &&
      last !== undefined &&
      ((before.x === last.x && last.x === point.x) || (before.y === last.y && last.y === point.y))
    ) {
      exact[exact.length - 1] = point;
      continue;
    }
    exact.push(point);
  }
  const simplified = simplify(exact);
  for (const [start, end] of adjacentPairs(simplified)) {
    if (start.x !== end.x && start.y !== end.y) {
      return exact;
    }
  }
  return simplified;
}

function reconstructRoute(
  grid: Grid,
  parent: Int32Array,
  startPins: readonly Pin[],
  goalState: number,
): Point[] {
  const { xs, ys, nx } = grid;
  const reversed: Point[] = [];
  let cursor = goalState;
  while (cursor >= 0) {
    const cell = cursor >> 2;
    const xi = cell % nx;
    const yi = (cell - xi) / nx;
    reversed.push({ x: xs[xi] ?? 0, y: ys[yi] ?? 0 });
    cursor = parent[cursor] ?? -1;
  }
  const startPin = startPins[-cursor - 1];
  if (startPin !== undefined) {
    reversed.push({ x: xs[startPin.xi] ?? 0, y: ys[startPin.yi] ?? 0 });
  }
  reversed.reverse();
  return simplifyOrthogonal(reversed);
}

function seedStartPins(
  grid: Grid,
  scratch: SearchScratch,
  startPins: readonly Pin[],
  targetBox: Box,
  stamp: number,
): void {
  const { xs, ys, nx, ny, hBlocked, vBlocked, hCost, vCost } = grid;
  for (let pinIndex = 0; pinIndex < startPins.length; pinIndex++) {
    const pin = startPins[pinIndex];
    if (pin === undefined) {
      continue;
    }
    let nxi = pin.xi;
    let nyi = pin.yi;
    let stepCost = -1;
    if (pin.dir === DIR_RIGHT && pin.xi + 1 < nx) {
      const cell = pin.yi * nx + pin.xi;
      if (hBlocked[cell] === 0) {
        nxi = pin.xi + 1;
        stepCost = hCost[cell] ?? 0;
      }
    } else if (pin.dir === DIR_LEFT && pin.xi > 0) {
      const cell = pin.yi * nx + (pin.xi - 1);
      if (hBlocked[cell] === 0) {
        nxi = pin.xi - 1;
        stepCost = hCost[cell] ?? 0;
      }
    } else if (pin.dir === DIR_DOWN && pin.yi + 1 < ny) {
      const cell = pin.yi * nx + pin.xi;
      if (vBlocked[cell] === 0) {
        nyi = pin.yi + 1;
        stepCost = vCost[cell] ?? 0;
      }
    } else if (pin.dir === DIR_UP && pin.yi > 0) {
      const cell = (pin.yi - 1) * nx + pin.xi;
      if (vBlocked[cell] === 0) {
        nyi = pin.yi - 1;
        stepCost = vCost[cell] ?? 0;
      }
    }
    if (stepCost < 0) {
      continue;
    }
    const state = (nyi * nx + nxi) * 4 + pin.dir;
    const nextG = pin.penalty + stepCost;
    if (
      scratch.seen[state] !== stamp ||
      nextG < (scratch.dist[state] ?? Number.POSITIVE_INFINITY)
    ) {
      scratch.seen[state] = stamp;
      scratch.dist[state] = nextG;
      scratch.parent[state] = -(pinIndex + 1);
      heapPush(scratch, nextG + distanceToBox(xs[nxi] ?? 0, ys[nyi] ?? 0, targetBox), state);
    }
  }
}

function searchRoute(
  grid: Grid,
  scratch: SearchScratch,
  startPins: readonly Pin[],
  goalPins: readonly Pin[],
  targetBox: Box,
): Point[] | undefined {
  const { xs, ys, nx, ny, hBlocked, vBlocked, hCost, vCost } = grid;
  scratch.stamp += 1;
  const stamp = scratch.stamp;
  scratch.heapSize = 0;

  const goalPenalty = new Map<number, number>();
  for (const pin of goalPins) {
    const state = (pin.yi * nx + pin.xi) * 4 + pin.dir;
    const existing = goalPenalty.get(state);
    if (existing === undefined || pin.penalty < existing) {
      goalPenalty.set(state, pin.penalty);
    }
  }
  if (goalPenalty.size === 0) {
    return undefined;
  }

  seedStartPins(grid, scratch, startPins, targetBox, stamp);

  let bestCost = Number.POSITIVE_INFINITY;
  let bestState = -1;

  const relax = (
    parentState: number,
    currentG: number,
    currentAxis: number,
    nxi: number,
    nyi: number,
    nextDir: Dir,
    stepCost: number,
  ) => {
    const nextG = currentG + stepCost + (nextDir >> 1 === currentAxis ? 0 : BEND);
    const nextState = (nyi * nx + nxi) * 4 + nextDir;
    if (
      scratch.seen[nextState] !== stamp ||
      nextG < (scratch.dist[nextState] ?? Number.POSITIVE_INFINITY)
    ) {
      scratch.seen[nextState] = stamp;
      scratch.dist[nextState] = nextG;
      scratch.parent[nextState] = parentState;
      const nextF = nextG + distanceToBox(xs[nxi] ?? 0, ys[nyi] ?? 0, targetBox);
      if (nextF < bestCost) {
        heapPush(scratch, nextF, nextState);
      }
    }
  };

  while (scratch.heapSize > 0) {
    const score = scratch.heapF[0] ?? 0;
    if (score >= bestCost) {
      break;
    }
    const state = heapPopState(scratch);
    const currentG = scratch.dist[state] ?? Number.POSITIVE_INFINITY;
    const cell = state >> 2;
    const dir = state & 3;
    const xi = cell % nx;
    const yi = (cell - xi) / nx;
    const heuristic = distanceToBox(xs[xi] ?? 0, ys[yi] ?? 0, targetBox);
    if (score > currentG + heuristic + 1e-4) {
      continue;
    }

    const endPenalty = goalPenalty.get(state);
    if (endPenalty !== undefined && currentG + endPenalty < bestCost) {
      bestCost = currentG + endPenalty;
      bestState = state;
    }

    const reverseDir = dir ^ 1;
    const currentAxis = dir >> 1;
    const rowOffset = yi * nx;
    if (reverseDir !== DIR_RIGHT && xi + 1 < nx && hBlocked[rowOffset + xi] === 0) {
      relax(state, currentG, currentAxis, xi + 1, yi, DIR_RIGHT, hCost[rowOffset + xi] ?? 0);
    }
    if (reverseDir !== DIR_LEFT && xi > 0 && hBlocked[rowOffset + xi - 1] === 0) {
      relax(state, currentG, currentAxis, xi - 1, yi, DIR_LEFT, hCost[rowOffset + xi - 1] ?? 0);
    }
    if (reverseDir !== DIR_DOWN && yi + 1 < ny && vBlocked[rowOffset + xi] === 0) {
      relax(state, currentG, currentAxis, xi, yi + 1, DIR_DOWN, vCost[rowOffset + xi] ?? 0);
    }
    if (reverseDir !== DIR_UP && yi > 0 && vBlocked[rowOffset - nx + xi] === 0) {
      relax(state, currentG, currentAxis, xi, yi - 1, DIR_UP, vCost[rowOffset - nx + xi] ?? 0);
    }
  }

  return bestState >= 0 ? reconstructRoute(grid, scratch.parent, startPins, bestState) : undefined;
}

function recordHorizontalSegment(grid: Grid, y: number, minX: number, maxX: number): void {
  const { xs, ys, nx, ny, hCost, vCost } = grid;
  const xStart = Math.max(0, lowerBound(xs, minX) - 1);
  const xEnd = Math.min(nx - 1, lowerBound(xs, maxX + TOUCH_EPS));
  const yStart = lowerBound(ys, y - APART);
  for (let yi = yStart; yi < ny; yi++) {
    const dist = Math.abs((ys[yi] ?? 0) - y);
    if ((ys[yi] ?? 0) > y + APART) {
      break;
    }
    if (dist >= APART - 0.01) {
      continue;
    }
    const rowOffset = yi * nx;
    for (let xi = xStart; xi < xEnd; xi++) {
      const overlap = overlapLength(xs[xi] ?? 0, xs[xi + 1] ?? 0, minX, maxX);
      if (overlap > 0) {
        hCost[rowOffset + xi] = (hCost[rowOffset + xi] ?? 0) + edgeOverlapPenalty(overlap, dist);
      }
    }
  }
  const yCrossStart = Math.max(0, lowerBound(ys, y - TOUCH_EPS) - 1);
  const yCrossEnd = Math.min(ny - 1, lowerBound(ys, y + TOUCH_EPS) + 1);
  for (let xi = xStart; xi <= xEnd; xi++) {
    const x = xs[xi] ?? 0;
    if (x <= minX + TOUCH_EPS || x >= maxX - TOUCH_EPS) {
      continue;
    }
    for (let yi = yCrossStart; yi < yCrossEnd; yi++) {
      const y1 = ys[yi] ?? 0;
      const y2 = ys[yi + 1] ?? y1;
      if (y > y1 + TOUCH_EPS && y < y2 - TOUCH_EPS) {
        vCost[yi * nx + xi] = (vCost[yi * nx + xi] ?? 0) + CROSSING_COST;
      } else if (Math.abs(y - y1) <= TOUCH_EPS || Math.abs(y - y2) <= TOUCH_EPS) {
        vCost[yi * nx + xi] = (vCost[yi * nx + xi] ?? 0) + CROSSING_COST / 2;
      }
    }
  }
}

function recordVerticalSegment(grid: Grid, x: number, minY: number, maxY: number): void {
  const { xs, ys, nx, ny, hCost, vCost } = grid;
  const yStart = Math.max(0, lowerBound(ys, minY) - 1);
  const yEnd = Math.min(ny - 1, lowerBound(ys, maxY + TOUCH_EPS));
  const xStart = lowerBound(xs, x - APART);
  for (let xi = xStart; xi < nx; xi++) {
    const dist = Math.abs((xs[xi] ?? 0) - x);
    if ((xs[xi] ?? 0) > x + APART) {
      break;
    }
    if (dist >= APART - 0.01) {
      continue;
    }
    for (let yi = yStart; yi < yEnd; yi++) {
      const overlap = overlapLength(ys[yi] ?? 0, ys[yi + 1] ?? 0, minY, maxY);
      if (overlap > 0) {
        vCost[yi * nx + xi] = (vCost[yi * nx + xi] ?? 0) + edgeOverlapPenalty(overlap, dist);
      }
    }
  }
  const xCrossStart = Math.max(0, lowerBound(xs, x - TOUCH_EPS) - 1);
  const xCrossEnd = Math.min(nx - 1, lowerBound(xs, x + TOUCH_EPS) + 1);
  for (let yi = yStart; yi <= yEnd; yi++) {
    const y = ys[yi] ?? 0;
    if (y <= minY + TOUCH_EPS || y >= maxY - TOUCH_EPS) {
      continue;
    }
    const rowOffset = yi * nx;
    for (let xi = xCrossStart; xi < xCrossEnd; xi++) {
      const x1 = xs[xi] ?? 0;
      const x2 = xs[xi + 1] ?? x1;
      if (x > x1 + TOUCH_EPS && x < x2 - TOUCH_EPS) {
        hCost[rowOffset + xi] = (hCost[rowOffset + xi] ?? 0) + CROSSING_COST;
      } else if (Math.abs(x - x1) <= TOUCH_EPS || Math.abs(x - x2) <= TOUCH_EPS) {
        hCost[rowOffset + xi] = (hCost[rowOffset + xi] ?? 0) + CROSSING_COST / 2;
      }
    }
  }
}

function recordRoute(grid: Grid, points: readonly Point[]): void {
  for (const [start, end] of adjacentPairs(points)) {
    if (Math.abs(start.y - end.y) < TOUCH_EPS) {
      recordHorizontalSegment(grid, start.y, Math.min(start.x, end.x), Math.max(start.x, end.x));
    } else if (Math.abs(start.x - end.x) < TOUCH_EPS) {
      recordVerticalSegment(grid, start.x, Math.min(start.y, end.y), Math.max(start.y, end.y));
    }
  }
}

/**
 * A line for each of `links`, by link id, from `src` to `dst`: at right angles, around every closed
 * box and every open container's title, and beside the lines at rest where there is room. A line to
 * an open container ends at its title.
 */
export function impliedLines(
  { nodes, edges }: AtlasGeometry,
  links: readonly LayoutLink[],
): Map<string, Point[]> {
  if (links.length === 0) {
    return new Map();
  }
  const boxesByKey = new Map<string, Box>();
  const solid: Box[] = [];
  for (const node of nodes) {
    const box = clickBox(node);
    boxesByKey.set(node.key, box);
    solid.push(box);
  }

  const degrees = new Map<string, number>();
  const resolved: ResolvedLink[] = [];
  for (const link of links) {
    const from = boxesByKey.get(link.src);
    const to = boxesByKey.get(link.dst);
    if (from === undefined || to === undefined) {
      continue;
    }
    degrees.set(link.src, (degrees.get(link.src) ?? 0) + 1);
    degrees.set(link.dst, (degrees.get(link.dst) ?? 0) + 1);
    resolved.push({ link, from, to, span: boxCenterSpan(from, to) });
  }
  if (resolved.length === 0) {
    return new Map();
  }

  const ordered = resolved.toSorted(
    (left, right) => left.span - right.span || left.link.id.localeCompare(right.link.id),
  );
  const resting = extractRestingSegments(edges);
  const grid = buildGrid(solid, ordered, resting, degrees);
  const scratch = createScratch(grid.nx * grid.ny * 4);
  const routes = new Map<string, Point[]>();

  for (const { link, from, to } of ordered) {
    const startPins = boxPins(from, to, grid.xs, grid.ys, degrees.get(link.src) ?? 1, true);
    const goalPins = boxPins(to, from, grid.xs, grid.ys, degrees.get(link.dst) ?? 1, false);
    const route =
      searchRoute(grid, scratch, startPins, goalPins, to) ??
      searchRoute(
        grid,
        scratch,
        allBorderPins(from, grid.xs, grid.ys, true),
        allBorderPins(to, grid.xs, grid.ys, false),
        to,
      );
    if (route !== undefined) {
      routes.set(link.id, route);
      recordRoute(grid, route);
    }
  }
  return routes;
}
