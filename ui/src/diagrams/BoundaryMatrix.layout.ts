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

const isExternal = (d: ShowEntityDetail) => {
  const body = bodyOf(d.entity.body);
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
  const visit = (d: ShowEntityDetail, depth: number) => {
    const k = keyOf(d.entity.key);
    if (seen.has(k) || isExternal(d)) {
      return;
    }
    seen.add(k);
    out.push({ detail: d, depth });
    for (const c of [...graph.children(d.entity.key)].sort(byLoc)) {
      visit(c, depth + 1);
    }
  };
  const sorted = [...all].sort(byLoc);
  for (const d of sorted) {
    if (!hasParent.has(keyOf(d.entity.key))) {
      visit(d, 0);
    }
  }
  // Anything a parent cycle kept unreachable, then the externals.
  for (const d of sorted) {
    visit(d, 0);
  }
  for (const d of sorted) {
    if (isExternal(d)) {
      out.push({ detail: d, depth: 0 });
    }
  }
  return out;
}

export function layoutBoundaryMatrix(graph: Graph, measure: Measure): BoundaryMatrixGeometry {
  const ordered = order(graph);
  const n = ordered.length;
  const at = new Map(ordered.map((o, i) => [keyOf(o.detail.entity.key), i]));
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

  const cellBox = (r: number, c: number): Box => ({
    x: lane + c * CELL,
    y: HEAD_H + r * CELL,
    w: CELL,
    h: CELL,
  });
  const columnHeads = rows.map((row, c) => {
    const l = textLabel(row.number, 'mono-s', 0, 0, measure, { h: HEAD_H });
    l.box.x = lane + c * CELL + (CELL - l.box.w) / 2;
    labels.push(l);
    return cellBox(-1, c);
  });
  const rowHeads = rows.map((_, r) => ({ x: 0, y: HEAD_H + r * CELL, w: lane, h: CELL }));

  const cells: MatrixCell[] = [];
  for (let r = 0; r < n; r++) {
    for (let c = 0; c < n; c++) {
      const box = cellBox(r, c);
      cells.push({ row: r, col: c, box, diagonal: r === c });
      if (r === c) {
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
    const r = at.get(keyOf(src));
    const c = at.get(keyOf(dst));
    if (r === undefined || c === undefined) {
      return;
    }
    const id = `${r},${c}`;
    kinds[id] = [...(kinds[id] ?? []), kind];
  };
  for (const { detail } of ordered) {
    const key = detail.entity.key;
    for (const e of graph.outgoing(key, 'uses')) {
      mark(key, 'uses', e.dst);
    }
    for (const e of graph.outgoing(key, 'forbids')) {
      mark(key, 'forbids', e.dst);
    }
    for (const c of graph.children(key)) {
      mark(key, 'contains', c.entity.key);
    }
  }
  const marks: MatrixMark[] = [];
  for (const [id, list] of Object.entries(kinds)) {
    const [r = 0, c = 0] = id.split(',').map(Number);
    const box = cellBox(r, c);
    const sizes = list.map((k) => (k === 'contains' ? CONTAINS : MARK));
    let x = box.x + (CELL - sizes.reduce((a, b) => a + b, 0) - MARK_GAP * (list.length - 1)) / 2;
    list.forEach((kind, i) => {
      const size = sizes[i] ?? MARK;
      const m = square({ x: x + size / 2, y: box.y + CELL / 2 }, size);
      marks.push({ kind, row: r, col: c, box: m });
      rects.push(markRect(kind, m));
      x += size + MARK_GAP;
    });
  }

  // Legend under the matrix.
  let lx = lane;
  const ly = HEAD_H + n * CELL + LEGEND_DY;
  for (const kind of ['uses', 'forbids', 'contains'] as const) {
    const size = kind === 'contains' ? CONTAINS : MARK;
    rects.push(markRect(kind, square({ x: lx + MARK / 2, y: ly + ROW_LABEL_H / 2 }, size)));
    const note = textLabel(kind, 'note', lx + MARK + NOTE_GAP, ly, measure, { h: ROW_LABEL_H });
    labels.push(note);
    lx = note.box.x + note.box.w + LEGEND_GAP;
  }

  return {
    ...extent({ strokes, rects, labels }, lane + n * CELL),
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
const markRect = (kind: MarkKind, box: Box): Rect =>
  kind === 'uses'
    ? { box, fill: 'ink' }
    : kind === 'contains'
      ? { box, fill: 'rail' }
      : { box, fill: 'none', outline: 'forbid', slash: true };
