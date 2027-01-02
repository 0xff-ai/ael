// Tradeoff beam: a balance. What the tradeoff improves sits left of the fulcrum, what it
// degrades right of it; why it balances, what it acts through and the decisions citing it read
// underneath.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import type { ParsedTradeoff, TradeoffSpec } from '../ael/schema';
import type { Box, Drawing, Label, Rect, Stroke } from './geometry';
import { extent, flowRow, labelLane, paragraph, REF_H, refWidth, textLabel } from './geometry';
import type { Measure } from './measure';
import { LINE } from './measure';

export const BEAM_WIDTH = 640;

/** The tradeoff fields the beam draws (`assumes` is not among them). */
export const TRADEOFF_BEAM_FIELDS = [
  'through',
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
const INLINE_GAP = 12;

interface BeamSide {
  /** Index into the tradeoff's `sides`. */
  index: number;
  /** The whole side block. */
  box: Box;
  item: Label;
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
  const refRow = (keys: readonly EntityKey[], x: number, top: number, right: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, top, right, INLINE_GAP, REF_H, ROW_GAP);
    const out = keys.map(
      (key, i): Label => ({
        box: { x: points[i]?.x ?? x, y: points[i]?.y ?? top, w: widths[i] ?? 0, h: REF_H },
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
    const members = (tradeoff.sides ?? []).flatMap((side, index) =>
      side.direction === direction ? [{ s: side, index }] : [],
    );
    if (members.length === 0) {
      continue;
    }
    labels.push(textLabel(direction, 'section', x, 0, measure));
    let y = LINE.section + ROW_GAP;
    for (const { s: side, index } of members) {
      const top = y;
      const [item] = refRow([side.item], x, y, right).out;
      y += REF_H + LINE_GAP;
      const text = paragraph(side.explanation, 'body', x, y, half, measure);
      labels.push(text);
      y += text.box.h;
      if (item !== undefined) {
        sides.push({ index, box: { x, y: top, w: half, h: y - top }, item });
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
  if (tradeoff.rationale !== undefined) {
    rows.push({ label: 'Rationale', text: tradeoff.rationale });
  }
  if ((tradeoff.through ?? []).length > 0) {
    rows.push({ label: 'Through', refs: tradeoff.through ?? [] });
  }
  if ((tradeoff.citing_decisions ?? []).length > 0) {
    rows.push({ label: 'Cited by', refs: tradeoff.citing_decisions ?? [] });
  }
  const lane = labelLane(
    rows.map((r) => r.label),
    measure,
  );
  let y = rail + FULCRUM + UNDER_DY;
  for (const row of rows) {
    labels.push(textLabel(row.label, 'section', 0, y, measure, { h: LINE.body }));
    if (row.text === undefined) {
      y = refRow(row.refs ?? [], lane, y, width).bottom + ROW_GAP;
    } else {
      const text = paragraph(row.text, 'body', lane, y, width - lane, measure);
      labels.push(text);
      y += text.box.h + ROW_GAP;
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
