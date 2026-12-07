// The drawing vocabulary every diagram layout produces and the one renderer draws: hairline
// strokes, filled or outlined rectangles, and label boxes that HTML fills with refs, text and
// stamps. Coordinates are CSS px from the drawing's top-left corner.
import type { Graph } from '../ael/graph';
import { type EntityKey, keyOf, type Layer } from '../ael/keys';
import { titleOf } from '../ael/title';
import type { StampTone } from '../atoms';
import { LINE, type Measure, type TypeRole } from './measure';

export interface Point {
  x: number;
  y: number;
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** An open polyline, drawn as one 1.5px stroke with square caps and mitred joins. */
export type Stroke = readonly Point[];

/** Theme tokens a drawing may paint with. */
export type Paint = 'ink' | 'rail' | 'ground' | 'secondary' | 'forbid' | Layer;

export interface Rect {
  box: Box;
  fill: Paint | 'none';
  /** A 1.5px border inside the box. */
  outline?: Paint;
  /** A diagonal from bottom-left to top-right in the outline's paint. */
  slash?: boolean;
}

type LabelContent =
  | { kind: 'ref'; key: EntityKey }
  | { kind: 'text'; role: TypeRole; lines: readonly string[]; tone?: 'secondary' }
  | { kind: 'stamp'; text: string; tone: StampTone }
  /** Blast radius: the operation's plate (icon, title lines, key lines). */
  | { kind: 'plate'; key: EntityKey; lines: readonly string[]; id: readonly string[] };

export interface Label {
  box: Box;
  content: LabelContent;
}

export interface Drawing {
  /** Extent of everything drawn; never less than the diagram's declared width. */
  width: number;
  height: number;
  strokes: Stroke[];
  rects: Rect[];
  labels: Label[];
}

/** Hairline width of every stroke and outline. */
export const STROKE = 1.5;

export const REF_H = 20;
/** KindIcon 14 + 5px gap in front of a ref's title. */
const REF_ICON = 19;

/** One-line width of `<Ref entityKey>` as the atom renders it in `graph`. */
export function refWidth(key: EntityKey, graph: Graph, measure: Measure): number {
  const detail = graph.get(key);
  if (detail === undefined) return Math.ceil(measure(keyOf(key), 'mono'));
  const title = titleOf(detail.entity);
  return Math.ceil(REF_ICON + measure(title.text, title.mono ? 'mono' : 'strong'));
}

export const STAMP_H = 20;

/** Width of `<Stamp>`: uppercase mono 11 + 6px padding and a 1.5px border on each side. */
export const stampWidth = (text: string, measure: Measure): number =>
  Math.ceil(measure(text.toUpperCase(), 'mono-s') + 15);

export const textWidth = (text: string, role: TypeRole, measure: Measure): number =>
  Math.ceil(measure(text, role));

/** The lane left of a figure's rows: its widest caps label and 12px of air, never under 96. */
export const labelLane = (labels: readonly string[], measure: Measure): number =>
  Math.max(96, ...labels.map((label) => textWidth(label, 'caps', measure) + 12));

interface TextOptions {
  /**
   * Line-box height. A label sharing a row with taller text takes the row's height so the
   * renderer centres it on the same baseline. Default: the role's own line height.
   */
  h?: number;
  tone?: 'secondary';
}

/** A one-line text label at (x, y). */
export function textLabel(
  text: string,
  role: TypeRole,
  x: number,
  y: number,
  measure: Measure,
  { h = LINE[role], tone }: TextOptions = {},
): Label {
  const content: LabelContent =
    tone === undefined
      ? { kind: 'text', role, lines: [text] }
      : { kind: 'text', role, lines: [text], tone };
  return { box: { x, y, w: textWidth(text, role, measure), h }, content };
}

/**
 * Greedy word wrap to `maxW`. A word wider than `maxW` on its own is broken between
 * characters, so no line is ever wider than `maxW` (unless one glyph is).
 */
export function wrap(text: string, role: TypeRole, maxW: number, measure: Measure): string[] {
  const lines: string[] = [];
  let line = '';
  const fits = (s: string) => measure(s, role) <= maxW;
  for (const word of text.split(/\s+/).filter((w) => w !== '')) {
    const joined = line === '' ? word : `${line} ${word}`;
    if (fits(joined)) {
      line = joined;
      continue;
    }
    if (line !== '') lines.push(line);
    line = '';
    for (const ch of word) {
      if (line !== '' && !fits(line + ch)) {
        lines.push(line);
        line = '';
      }
      line += ch;
    }
  }
  if (line !== '' || lines.length === 0) lines.push(line);
  return lines;
}

/** A wrapped text label whose box is as wide as its widest line. */
export function paragraph(
  text: string,
  role: TypeRole,
  x: number,
  y: number,
  maxW: number,
  measure: Measure,
): Label {
  const lines = wrap(text, role, maxW, measure);
  const w = Math.min(maxW, Math.max(...lines.map((l) => textWidth(l, role, measure))));
  return { box: { x, y, w, h: lines.length * LINE[role] }, content: { kind: 'text', role, lines } };
}

/**
 * Places items of the given widths left to right from x0, `gap` apart, starting a new row
 * `rowH + rowGap` lower when the next item would pass `right`. Returns each item's origin.
 */
export function flowRow(
  widths: readonly number[],
  x0: number,
  y0: number,
  right: number,
  gap: number,
  rowH: number,
  rowGap: number,
): { points: Point[]; bottom: number } {
  const points: Point[] = [];
  let x = x0;
  let y = y0;
  for (const w of widths) {
    if (x > x0 && x + w > right) {
      x = x0;
      y += rowH + rowGap;
    }
    points.push({ x, y });
    x += w + gap;
  }
  return { points, bottom: widths.length === 0 ? y0 : y + rowH };
}

export type Direction = 'left' | 'right' | 'up' | 'down';

const CHEVRON = 4;

/** A small open arrowhead whose tip is at `tip`, pointing `dir`. */
export function chevron(tip: Point, dir: Direction): Stroke {
  const { x, y } = tip;
  const s = CHEVRON;
  switch (dir) {
    case 'right':
      return [
        { x: x - s, y: y - s },
        { x, y },
        { x: x - s, y: y + s },
      ];
    case 'left':
      return [
        { x: x + s, y: y - s },
        { x, y },
        { x: x + s, y: y + s },
      ];
    case 'up':
      return [
        { x: x - s, y: y + s },
        { x, y },
        { x: x + s, y: y + s },
      ];
    case 'down':
      return [
        { x: x - s, y: y - s },
        { x, y },
        { x: x + s, y: y - s },
      ];
  }
}

/** A square of side `size` centred on `c`. */
export const square = (c: Point, size: number): Box => ({
  x: c.x - size / 2,
  y: c.y - size / 2,
  w: size,
  h: size,
});

/**
 * Width (at least `minWidth`) and height covering every rect, label and stroke centre line;
 * square caps may overhang by half a stroke, so drawings render with overflow visible.
 */
export function extent(
  parts: Pick<Drawing, 'strokes' | 'rects' | 'labels'>,
  minWidth: number,
): { width: number; height: number } {
  let right = minWidth;
  let bottom = 0;
  const grow = (x: number, y: number) => {
    right = Math.max(right, x);
    bottom = Math.max(bottom, y);
  };
  for (const s of parts.strokes) for (const p of s) grow(p.x, p.y);
  for (const r of parts.rects) grow(r.box.x + r.box.w, r.box.y + r.box.h);
  for (const l of parts.labels) grow(l.box.x + l.box.w, l.box.y + l.box.h);
  return { width: Math.ceil(right), height: Math.ceil(bottom) };
}
