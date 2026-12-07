// Tradeoff beam: a balance. What the tradeoff improves sits left of the fulcrum, what it
// degrades right of it; why it balances, what it acts through and the decisions citing it read
// underneath.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import type { ParsedTradeoff, TradeoffSpec } from '../ael/schema';
import {
  type Box,
  type Drawing,
  extent,
  flowRow,
  type Label,
  labelLane,
  paragraph,
  REF_H,
  type Rect,
  refWidth,
  type Stroke,
  textLabel,
} from './geometry';
import { LINE, type Measure } from './measure';

export const BEAM_WIDTH = 640;

/** The tradeoff fields the beam draws (`assumes` is not among them). */
export const TRADEOFF_BEAM_FIELDS = [
  'via',
  'sides',
] as const satisfies readonly (keyof TradeoffSpec)[];

const FULCRUM = 12;
/** Between the two halves, around the fulcrum. */
const MIDDLE = 32;
const SIDE_GAP = 16;
const LINE_GAP = 4;
const RAIL_DY = 16;
const UNDER_DY = 20;
const ROW_GAP = 6;
const GAP = 8;
const INLINE_GAP = 12;

interface BeamSide {
  /** Index into the tradeoff's `sides`. */
  index: number;
  /** The whole side block. */
  box: Box;
  item: Label;
  measures: Label[];
}

interface TradeoffBeamGeometry extends Drawing {
  rail: number;
  fulcrum: Box;
  sides: BeamSide[];
}

interface TradeoffBeamInput {
  tradeoff: ParsedTradeoff;
  graph: Graph;
}

export function layoutTradeoffBeam(
  { tradeoff, graph }: TradeoffBeamInput,
  measure: Measure,
): TradeoffBeamGeometry {
  // Halves share the width; a ref wider than its half widens both, and the beam scrolls.
  const half = Math.max(
    (BEAM_WIDTH - MIDDLE) / 2,
    ...(tradeoff.sides ?? []).map((s) => refWidth(s.item, graph, measure)),
  );
  const width = 2 * half + MIDDLE;
  const labels: Label[] = [];
  const rects: Rect[] = [];
  const strokes: Stroke[] = [];
  const refRow = (keys: readonly EntityKey[], x: number, y: number, right: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, y, right, INLINE_GAP, REF_H, ROW_GAP);
    const out = keys.map(
      (key, i): Label => ({
        box: { x: points[i]?.x ?? x, y: points[i]?.y ?? y, w: widths[i] ?? 0, h: REF_H },
        content: { kind: 'ref', key },
      }),
    );
    labels.push(...out);
    return { out, bottom };
  };

  const sides: BeamSide[] = [];
  let tallest = 0;
  for (const direction of ['improves', 'degrades'] as const) {
    const x = direction === 'improves' ? 0 : width - half;
    const right = x + half;
    const members = (tradeoff.sides ?? []).flatMap((s, index) =>
      s.direction === direction ? [{ s, index }] : [],
    );
    if (members.length === 0) continue;
    labels.push(textLabel(direction, 'caps', x, 0, measure));
    let y = LINE.caps + ROW_GAP;
    for (const { s, index } of members) {
      const top = y;
      const [item] = refRow([s.item], x, y, right).out;
      y += REF_H + LINE_GAP;
      const text = paragraph(s.explanation, 'body', x, y, half, measure);
      labels.push(text);
      y += text.box.h;
      let measures: Label[] = [];
      if ((s.measures ?? []).length > 0) {
        y += LINE_GAP;
        const note = textLabel('measured by', 'note', x, y, measure, { h: REF_H });
        labels.push(note);
        const row = refRow(s.measures ?? [], note.box.x + note.box.w + GAP, y, right);
        measures = row.out;
        y = row.bottom;
      }
      if (item !== undefined) {
        sides.push({ index, box: { x, y: top, w: half, h: y - top }, item, measures });
      }
      y += SIDE_GAP;
    }
    tallest = Math.max(tallest, y - SIDE_GAP);
  }

  const rail = tallest + RAIL_DY;
  strokes.push([
    { x: 0, y: rail },
    { x: width, y: rail },
  ]);
  const fulcrum: Box = { x: width / 2 - FULCRUM / 2, y: rail, w: FULCRUM, h: FULCRUM };
  rects.push({ box: fulcrum, fill: 'ink' });

  const rows: { label: string; text?: string; refs?: readonly EntityKey[] }[] = [];
  if (tradeoff.rationale !== undefined) rows.push({ label: 'Rationale', text: tradeoff.rationale });
  if ((tradeoff.via ?? []).length > 0) rows.push({ label: 'Via', refs: tradeoff.via ?? [] });
  if ((tradeoff.citing_decisions ?? []).length > 0) {
    rows.push({ label: 'Cited by', refs: tradeoff.citing_decisions ?? [] });
  }
  const lane = labelLane(
    rows.map((r) => r.label),
    measure,
  );
  let y = rail + FULCRUM + UNDER_DY;
  for (const r of rows) {
    labels.push(textLabel(r.label, 'caps', 0, y, measure, { h: LINE.body }));
    if (r.text !== undefined) {
      const p = paragraph(r.text, 'body', lane, y, width - lane, measure);
      labels.push(p);
      y += p.box.h + ROW_GAP;
    } else {
      y = refRow(r.refs ?? [], lane, y, width).bottom + ROW_GAP;
    }
  }

  return {
    ...extent({ strokes, rects, labels }, width),
    strokes,
    rects,
    labels,
    rail,
    fulcrum,
    sides,
  };
}
