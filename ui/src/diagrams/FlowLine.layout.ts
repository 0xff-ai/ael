// Flow line: a flow's steps as rows on one vertical line, in declared order.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { layerOf } from '../ael/keys';
import type { FlowSpec } from '../ael/schema';
import { triggerSource } from '../ael/schema';
import type { Drawing, Label, Rect, Stroke } from './geometry';
import {
  extent,
  flowRow,
  labelLane,
  paragraph,
  REF_H,
  refWidth,
  square,
  textLabel,
  textWidth,
} from './geometry';
import type { Measure } from './measure';

export const FLOW_WIDTH = 640;

/** The flow fields the flow line draws. */
export const FLOW_LINE_FIELDS = [
  'triggered_by',
  'recovers',
  'steps',
  'preserves',
] as const satisfies readonly (keyof FlowSpec)[];

const TRIGGERED_BY = 'Triggered by';
const RECOVERS = 'Recovers';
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
export const stepText = (action: string): string => action.replace(/^\s*\d+[.)]\s+/, '');

const number = (index: number) => String(index + 1).padStart(2, '0');

export function layoutFlowLine({ spec, graph }: FlowLineInput, measure: Measure): FlowLineGeometry {
  const width = FLOW_WIDTH;
  const steps = spec.steps ?? [];

  const triggers = spec.triggered_by ?? [];
  const recovers = spec.recovers ?? [];

  // One text column for header values and step content, so both start on the same x.
  const column = Math.ceil(
    Math.max(
      MIN_COLUMN,
      NUMBER_X + textWidth(number(Math.max(0, steps.length - 1)), 'mono-s', measure) + LANE_PAD,
      ...(triggers.length > 0 ? [textWidth(TRIGGERED_BY, 'section', measure) + LANE_PAD] : []),
      ...(recovers.length > 0 ? [textWidth(RECOVERS, 'section', measure) + LANE_PAD] : []),
    ),
  );

  const labels: Label[] = [];
  const rects: Rect[] = [];
  const strokes: Stroke[] = [];
  const refsRow = (keys: readonly EntityKey[], x: number, rowY: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, rowY, width, INLINE_GAP, REF_H, HEAD_GAP);
    keys.forEach((key, index) => {
      const point = points[index];
      if (point !== undefined) {
        labels.push({
          box: { x: point.x, y: point.y, w: widths[index] ?? 0, h: REF_H },
          content: { kind: 'ref', key },
        });
      }
    });
    return bottom;
  };

  let y = 0;
  if (triggers.length > 0) {
    labels.push(textLabel(TRIGGERED_BY, 'section', 0, y, measure, { h: ROW_H }));
    for (const trigger of triggers) {
      const { condition } = trigger;
      y = refsRow([triggerSource(trigger)], column, y) + HEAD_GAP;
      if (condition !== undefined) {
        const conditionLabel = paragraph(condition, 'body', column, y, width - column, measure);
        labels.push(conditionLabel);
        y = conditionLabel.box.y + conditionLabel.box.h + HEAD_GAP;
      }
    }
  }
  if (recovers.length > 0) {
    labels.push(textLabel(RECOVERS, 'section', 0, y, measure, { h: ROW_H }));
    y = refsRow(recovers, column, y) + HEAD_GAP;
  }
  if (y > 0) {
    y += STEP_GAP - HEAD_GAP;
  }

  const out: FlowRow[] = [];
  const markerYs: number[] = [];
  steps.forEach((flowStep, step) => {
    labels.push(textLabel(number(step), 'mono-s', NUMBER_X, y, measure, { h: ROW_H }));
    const content: Label =
      flowStep.run === undefined
        ? paragraph(stepText(flowStep.action ?? ''), 'body', column, y, width - column, measure)
        : {
            box: { x: column, y, w: refWidth(flowStep.run, graph, measure), h: REF_H },
            content: { kind: 'ref', key: flowStep.run },
          };
    labels.push(content);
    const cy = y + ROW_H / 2;
    markerYs.push(cy);
    rects.push(
      flowStep.run === undefined
        ? { box: square({ x: LINE_X, y: cy }, MARKER), fill: 'ground', outline: 'rail' }
        : { box: square({ x: LINE_X, y: cy }, MARKER), fill: layerOf(flowStep.run.kind) },
    );
    out.push({ step, y, content });
    y += Math.max(ROW_H, content.box.h);

    if (flowStep.run !== undefined && flowStep.action !== undefined) {
      y += ERROR_GAP;
      const actionLabel = paragraph(flowStep.action, 'note', column, y, width - column, measure);
      labels.push(actionLabel);
      y += actionLabel.box.h;
    }

    if (flowStep.on_error !== undefined) {
      y += ERROR_GAP;
      const ey = y + ROW_H / 2;
      const marker = square({ x: NUMBER_X + BRANCH_MARKER / 2, y: ey }, BRANCH_MARKER);
      strokes.push([
        { x: LINE_X, y: ey },
        { x: marker.x, y: ey },
      ]);
      rects.push({ box: marker, fill: 'ground', outline: 'rail' });
      const label = textLabel('On error', 'section', column, y, measure, { h: ROW_H });
      labels.push(label);
      y = refsRow([flowStep.on_error], label.box.x + label.box.w + GAP, y);
    }
    y += STEP_GAP;
  });

  const first = markerYs[0];
  const last = markerYs.at(-1);
  if (first !== undefined && last !== undefined && last > first) {
    strokes.unshift([
      { x: LINE_X, y: first },
      { x: LINE_X, y: last },
    ]);
  }
  y += FOOT_DY - STEP_GAP;

  if (spec.preserves !== undefined) {
    const label = 'Preserves';
    labels.push(textLabel(label, 'section', 0, y, measure, { h: ROW_H }));
    y = refsRow(spec.preserves, labelLane([label], measure), y) + HEAD_GAP;
  }

  return { ...extent({ strokes, rects, labels }, width), strokes, rects, labels, rows: out };
}
