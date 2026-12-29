// Boundary matrix: who may depend on whom. Rows are the depending component, columns the
// dependency; marks come from the engine's `uses`, `forbids` and `parent` edges.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { titleOf } from '../ael/title';
import type { Box, Drawing, Label, Rect, Stroke } from './geometry';
import { extent, square, textLabel, textWidth } from './geometry';
import type { Measure } from './measure';

const CELL = 32;
const HEAD_H = 24;
const NUMBER_LANE = 24;
const INDENT = 14;
const MIN_LANE = 176;
const LANE_PAD = 12;
const NOTE_GAP = 6;
const ROW_LABEL_H = 20;
const MARK = 12;
const CONTAINS = 6;
const DOT = 4;
const MARK_GAP = 4;
const LEGEND_DY = 16;
const LEGEND_GAP = 20;

export type MarkKind = 'uses' | 'forbids' | 'contains';

interface MatrixRow {
  key: EntityKey;
  /** `01`.., shared by the row and the column of this component. */
  number: string;
  depth: number;
  external: boolean;
}

export interface MatrixCell {
  row: number;
  col: number;
  box: Box;
  diagonal: boolean;
}

interface MatrixMark {
  kind: MarkKind;
  row: number;
  col: number;
  box: Box;
}

export interface BoundaryMatrixGeometry extends Drawing {
  rows: MatrixRow[];
  /** Row-major, rows.length squared. */
  cells: MatrixCell[];
  marks: MatrixMark[];
  /** Row header boxes (number lane and title), for hover targets. */
  rowHeads: Box[];
  columnHeads: Box[];
}

const isExternal = (detail: ShowEntityDetail) => {
  const body = bodyOf(detail.entity.body);
  return body.kind === 'component' && body.spec.external;
};

/** Declaration order: file, then line; entities without a location last, by id. */
const byLoc = (a: ShowEntityDetail, b: ShowEntityDetail): number => {
  const la = a.entity.loc;
  const lb = b.entity.loc;
  if (la === undefined || lb === undefined) {
    return (
      Number(la === undefined) - Number(lb === undefined) ||
      a.entity.key.id.localeCompare(b.entity.key.id)
    );
  }
  return la.file.localeCompare(lb.file) || la.line - lb.line;
};

/** Components in declaration order, each parent followed by its children; externals last. */
function order(graph: Graph): { detail: ShowEntityDetail; depth: number }[] {
  const all = graph.byKind('component');
  const hasParent = new Set(
    all.flatMap((d) => graph.children(d.entity.key).map((c) => keyOf(c.entity.key))),
  );
  const out: { detail: ShowEntityDetail; depth: number }[] = [];
  const seen = new Set<string>();
  const visit = (detail: ShowEntityDetail, depth: number) => {
    const detailKey = keyOf(detail.entity.key);
    if (seen.has(detailKey) || isExternal(detail)) {
      return;
    }
    seen.add(detailKey);
    out.push({ detail, depth });
    for (const child of [...graph.children(detail.entity.key)].sort(byLoc)) {
      visit(child, depth + 1);
    }
  };
  const sorted = [...all].sort(byLoc);
  for (const detail of sorted) {
    if (!hasParent.has(keyOf(detail.entity.key))) {
      visit(detail, 0);
    }
  }
  // Anything a parent cycle kept unreachable, then the externals.
  for (const detail of sorted) {
    visit(detail, 0);
  }
  for (const detail of sorted) {
    if (isExternal(detail)) {
      out.push({ detail, depth: 0 });
    }
  }
  return out;
}

export function layoutBoundaryMatrix(graph: Graph, measure: Measure): BoundaryMatrixGeometry {
  const ordered = order(graph);
  const componentCount = ordered.length;
  const indexByKey = new Map(ordered.map((o, i) => [keyOf(o.detail.entity.key), i]));
  const rows: MatrixRow[] = ordered.map(({ detail, depth }, i) => ({
    key: detail.entity.key,
    number: String(i + 1).padStart(2, '0'),
    depth,
    external: isExternal(detail),
  }));

  const labels: Label[] = [];
  const rects: Rect[] = [];
  const strokes: Stroke[] = [];

  // Row labels decide the lane width before anything is placed right of it.
  const numberLane = Math.ceil(
    Math.max(NUMBER_LANE, ...rows.map((r) => textWidth(r.number, 'mono-s', measure) + NOTE_GAP)),
  );
  const rowLabels = ordered.map(({ detail, depth }, i) => {
    const title = titleOf(detail.entity);
    const y = HEAD_H + i * CELL + (CELL - ROW_LABEL_H) / 2;
    const x = numberLane + depth * INDENT;
    const external = rows[i]?.external === true;
    const name = textLabel(title.text, title.mono ? 'mono' : 'body', x, y, measure, {
      h: ROW_LABEL_H,
      ...(external ? { tone: 'secondary' as const } : {}),
    });
    const note = external
      ? textLabel('external', 'note', x + name.box.w + NOTE_GAP, y, measure, { h: ROW_LABEL_H })
      : undefined;
    const num = textLabel(rows[i]?.number ?? '', 'mono-s', 0, y, measure, { h: ROW_LABEL_H });
    return { num, name, note };
  });
  const lane = Math.ceil(
    Math.max(
      MIN_LANE,
      ...rowLabels.map(({ name, note }) => (note ?? name).box.x + (note ?? name).box.w + LANE_PAD),
    ),
  );
  for (const { num, name, note } of rowLabels) {
    labels.push(num, name, ...(note === undefined ? [] : [note]));
  }

  const cellBox = (rowIndex: number, colIndex: number): Box => ({
    x: lane + colIndex * CELL,
    y: HEAD_H + rowIndex * CELL,
    w: CELL,
    h: CELL,
  });
  const columnHeads = rows.map((row, colIndex) => {
    const columnLabel = textLabel(row.number, 'mono-s', 0, 0, measure, { h: HEAD_H });
    columnLabel.box.x = lane + colIndex * CELL + (CELL - columnLabel.box.w) / 2;
    labels.push(columnLabel);
    return cellBox(-1, colIndex);
  });
  const rowHeads = rows.map((_, r) => ({ x: 0, y: HEAD_H + r * CELL, w: lane, h: CELL }));

  const cells: MatrixCell[] = [];
  for (let rowIndex = 0; rowIndex < componentCount; rowIndex++) {
    for (let colIndex = 0; colIndex < componentCount; colIndex++) {
      const box = cellBox(rowIndex, colIndex);
      cells.push({ row: rowIndex, col: colIndex, box, diagonal: rowIndex === colIndex });
      if (rowIndex === colIndex) {
        rects.push({
          box: square({ x: box.x + CELL / 2, y: box.y + CELL / 2 }, DOT),
          fill: 'rail',
        });
      }
    }
  }

  // Marks per cell, in a fixed order, centred side by side when a cell holds more than one.
  const kinds: Record<string, MarkKind[]> = {};
  const mark = (src: EntityKey, kind: MarkKind, dst: EntityKey) => {
    const srcIndex = indexByKey.get(keyOf(src));
    const dstIndex = indexByKey.get(keyOf(dst));
    if (srcIndex === undefined || dstIndex === undefined) {
      return;
    }
    const id = `${srcIndex},${dstIndex}`;
    kinds[id] = [...(kinds[id] ?? []), kind];
  };
  for (const { detail } of ordered) {
    const key = detail.entity.key;
    for (const edge of graph.outgoing(key, 'uses')) {
      mark(key, 'uses', edge.dst);
    }
    for (const edge of graph.outgoing(key, 'forbids')) {
      mark(key, 'forbids', edge.dst);
    }
    for (const child of graph.children(key)) {
      mark(key, 'contains', child.entity.key);
    }
  }
  const marks: MatrixMark[] = [];
  for (const [id, list] of Object.entries(kinds)) {
    const [rowIndex = 0, colIndex = 0] = id.split(',').map(Number);
    const box = cellBox(rowIndex, colIndex);
    const sizes = list.map((k) => (k === 'contains' ? CONTAINS : MARK));
    let x = box.x + (CELL - sizes.reduce((a, b) => a + b, 0) - MARK_GAP * (list.length - 1)) / 2;
    list.forEach((kind, i) => {
      const size = sizes[i] ?? MARK;
      const markBox = square({ x: x + size / 2, y: box.y + CELL / 2 }, size);
      marks.push({ kind, row: rowIndex, col: colIndex, box: markBox });
      rects.push(markRect(kind, markBox));
      x += size + MARK_GAP;
    });
  }

  // Legend under the matrix.
  let lx = lane;
  const ly = HEAD_H + componentCount * CELL + LEGEND_DY;
  for (const kind of ['uses', 'forbids', 'contains'] as const) {
    const size = kind === 'contains' ? CONTAINS : MARK;
    rects.push(markRect(kind, square({ x: lx + MARK / 2, y: ly + ROW_LABEL_H / 2 }, size)));
    const note = textLabel(kind, 'note', lx + MARK + NOTE_GAP, ly, measure, { h: ROW_LABEL_H });
    labels.push(note);
    lx = note.box.x + note.box.w + LEGEND_GAP;
  }

  return {
    ...extent({ strokes, rects, labels }, lane + componentCount * CELL),
    strokes,
    rects,
    labels,
    rows,
    cells,
    marks,
    rowHeads,
    columnHeads,
  };
}

/**
 * uses: a filled ink square; forbids: a hollow square slashed in the forbid red (the prohibit
 * sign, squared); contains: a small rail square.
 */
const markRect = (kind: MarkKind, box: Box): Rect => {
  if (kind === 'uses') {
    return { box, fill: 'ink' };
  }
  if (kind === 'contains') {
    return { box, fill: 'rail' };
  }
  return { box, fill: 'none', outline: 'forbid', slash: true };
};
