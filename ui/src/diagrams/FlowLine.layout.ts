// Flow line: a flow's steps as rows on one vertical line, in declared order.
import type { Graph } from '../ael/graph';
import { type EntityKey, layerOf } from '../ael/keys';
import { type FlowSpec, stepMeta } from '../ael/schema';
import type { StampTone } from '../atoms';
import {
  chevron,
  type Drawing,
  extent,
  flowRow,
  type Label,
  labelLane,
  paragraph,
  REF_H,
  type Rect,
  refWidth,
  STAMP_H,
  type Stroke,
  square,
  stampWidth,
  textLabel,
  textWidth,
} from './geometry';
import type { Measure } from './measure';

export const FLOW_WIDTH = 640;

/** The flow fields the flow line draws (`mode` only in its header). */
export const FLOW_LINE_FIELDS = [
  'trigger',
  'watches',
  'recovers',
  'steps',
  'effects',
  'preserves',
] as const satisfies readonly (keyof FlowSpec)[];

const ROW_H = 20;
const MARKER = 14;
const BRANCH_MARKER = 10;
/** Centre of the line and of every step marker. */
const LINE_X = MARKER / 2;
const NUMBER_X = 32;
const MIN_COLUMN = 64;
const LANE_PAD = 12;
const GAP = 8;
const HEAD_GAP = 6;
const STEP_GAP = 12;
const ERROR_GAP = 6;
const FOOT_DY = 16;
const INLINE_GAP = 12;

interface FlowRow {
  /** Index into the flow's `steps`. */
  step: number;
  /** Row top. */
  y: number;
  /** What the step runs: a ref or its text. */
  content: Label;
}

interface FlowLineGeometry extends Drawing {
  rows: FlowRow[];
}

interface FlowLineInput {
  spec: FlowSpec;
  graph: Graph;
}

/** Step prose without the ordinal authors often type ("1. parse" -> "parse"): rows are numbered. */
export const stepText = (run: string): string => run.replace(/^\s*\d+[.)]\s+/, '');

const number = (i: number) => String(i + 1).padStart(2, '0');

export function layoutFlowLine({ spec, graph }: FlowLineInput, measure: Measure): FlowLineGeometry {
  const width = FLOW_WIDTH;
  const steps = spec.steps ?? [];

  const head: { label: string; value: EntityKey | string | readonly EntityKey[] }[] = [];
  if (spec.trigger !== undefined) head.push({ label: 'Trigger', value: spec.trigger });
  if (spec.watches !== undefined) head.push({ label: 'Watches', value: spec.watches });
  if (spec.recovers !== undefined) head.push({ label: 'Recovers', value: spec.recovers });

  // One text column for header values and step content, so both start on the same x.
  const column = Math.ceil(
    Math.max(
      MIN_COLUMN,
      NUMBER_X + textWidth(number(Math.max(0, steps.length - 1)), 'mono-s', measure) + LANE_PAD,
      ...head.map((h) => textWidth(h.label, 'caps', measure) + LANE_PAD),
    ),
  );

  const labels: Label[] = [];
  const rects: Rect[] = [];
  const strokes: Stroke[] = [];
  const refsRow = (keys: readonly EntityKey[], x: number, y: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, y, width, INLINE_GAP, REF_H, HEAD_GAP);
    keys.forEach((key, i) => {
      const p = points[i];
      if (p !== undefined) {
        labels.push({
          box: { x: p.x, y: p.y, w: widths[i] ?? 0, h: REF_H },
          content: { kind: 'ref', key },
        });
      }
    });
    return bottom;
  };

  let y = 0;
  for (const h of head) {
    labels.push(textLabel(h.label, 'caps', 0, y, measure, { h: ROW_H }));
    const v = h.value;
    if (typeof v === 'string') {
      const p = paragraph(v, 'body', column, y, width - column, measure);
      labels.push(p);
      y = p.box.y + p.box.h + HEAD_GAP;
    } else {
      y = refsRow(Array.isArray(v) ? v : [v], column, y) + HEAD_GAP;
    }
  }
  if (head.length > 0) y += STEP_GAP - HEAD_GAP;

  const out: FlowRow[] = [];
  const markerYs: number[] = [];
  steps.forEach((rawStep, step) => {
    const s = stepMeta(rawStep);
    labels.push(textLabel(number(step), 'mono-s', NUMBER_X, y, measure, { h: ROW_H }));
    const content: Label =
      typeof s.target === 'string'
        ? paragraph(stepText(s.target), 'body', column, y, width - column, measure)
        : {
            box: { x: column, y, w: refWidth(s.target, graph, measure), h: REF_H },
            content: { kind: 'ref', key: s.target },
          };
    labels.push(content);
    const cy = y + ROW_H / 2;
    markerYs.push(cy);
    rects.push(
      typeof s.target === 'string'
        ? { box: square({ x: LINE_X, y: cy }, MARKER), fill: 'ground', outline: 'rail' }
        : { box: square({ x: LINE_X, y: cy }, MARKER), fill: layerOf(s.target.kind) },
    );
    out.push({ step, y, content });
    y += Math.max(ROW_H, content.box.h);

    if (s.action !== undefined) {
      y += ERROR_GAP;
      const actionLabel = paragraph(s.action, 'note', column, y, width - column, measure);
      labels.push(actionLabel);
      y += actionLabel.box.h;
    }

    if (s.on_error !== undefined) {
      y += ERROR_GAP;
      const ey = y + ROW_H / 2;
      const marker = square({ x: NUMBER_X + BRANCH_MARKER / 2, y: ey }, BRANCH_MARKER);
      strokes.push([
        { x: LINE_X, y: ey },
        { x: marker.x, y: ey },
      ]);
      rects.push({ box: marker, fill: 'ground', outline: 'rail' });
      const caps = textLabel('On error', 'caps', column, y, measure, { h: ROW_H });
      labels.push(caps);
      y = refsRow([s.on_error], caps.box.x + caps.box.w + GAP, y);
    }
    y += STEP_GAP;
  });

  if (spec.mode === 'loop') {
    const cy = y + ROW_H / 2;
    markerYs.push(cy);
    rects.push({ box: square({ x: LINE_X, y: cy }, MARKER), fill: 'ground', outline: 'rail' });
    strokes.push(chevron({ x: LINE_X, y: cy - 2 }, 'up'));
    labels.push(textLabel('repeats', 'note', column, y, measure, { h: ROW_H }));
    y += ROW_H + STEP_GAP;
  }
  const first = markerYs[0];
  const last = markerYs.at(-1);
  if (first !== undefined && last !== undefined && last > first) {
    strokes.unshift([
      { x: LINE_X, y: first },
      { x: LINE_X, y: last },
    ]);
  }
  y += FOOT_DY - STEP_GAP;

  const foot: {
    label: string;
    stamps?: { texts: readonly string[]; tone: StampTone };
    refs?: readonly EntityKey[];
  }[] = [];
  const has = spec.effects?.has ?? [];
  const forbids = spec.effects?.forbids ?? [];
  if (has.length > 0) foot.push({ label: 'Effects', stamps: { texts: has, tone: 'direct' } });
  if (forbids.length > 0)
    foot.push({ label: 'Forbids', stamps: { texts: forbids, tone: 'forbidden' } });
  if (spec.preserves !== undefined) foot.push({ label: 'Preserves', refs: spec.preserves });
  const lane = labelLane(
    foot.map((f) => f.label),
    measure,
  );
  for (const f of foot) {
    labels.push(textLabel(f.label, 'caps', 0, y, measure, { h: ROW_H }));
    if (f.refs !== undefined) {
      y = refsRow(f.refs, lane, y) + HEAD_GAP;
      continue;
    }
    const { texts, tone } = f.stamps ?? { texts: [], tone: 'direct' };
    const widths = texts.map((t) => stampWidth(t, measure));
    const { points, bottom } = flowRow(widths, lane, y, width, GAP, STAMP_H, HEAD_GAP);
    texts.forEach((text, i) => {
      const p = points[i];
      if (p !== undefined) {
        labels.push({
          box: { x: p.x, y: p.y, w: widths[i] ?? 0, h: STAMP_H },
          content: { kind: 'stamp', text, tone },
        });
      }
    });
    y = bottom + HEAD_GAP;
  }

  return { ...extent({ strokes, rects, labels }, width), strokes, rects, labels, rows: out };
}
