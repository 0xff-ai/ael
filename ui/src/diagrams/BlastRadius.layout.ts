// Blast radius: what one operation touches. Reads feed the operation plate from the left,
// writes leave it to the right; what its calls reach sits underneath.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { OperationFootprint, OperationSpec } from '../ael/schema';
import { titleOf } from '../ael/title';
import type { Box, Drawing, Label, Rect, Stroke } from './geometry';
import { chevron, extent, flowRow, labelLane, REF_H, refWidth, textLabel, wrap } from './geometry';
import type { Measure } from './measure';
import { LINE } from './measure';

const BLAST_WIDTH = 640;

/** The operation fields the blast radius draws; a page showing it prints them nowhere else. */
export const BLAST_RADIUS_FIELDS = [
  'reads',
  'writes',
  'calls',
] as const satisfies readonly (keyof OperationSpec)[];

const SIDE = 200;
const PLATE = 184;
const COLUMN_GAP = 28;
const PLATE_PAD = 12;
const PLATE_ICON = 18 + 8;
const PLATE_ID_GAP = 4;
const MIN_PLATE_H = 96;
const REF_GAP = 10;
const SECTION_GAP = 6;
/** Strokes stop short of the box they point at. */
const CLEAR = 3;
const TIER_DY = 20;
const ROW_GAP = 6;
const GAP = 8;
const INLINE_GAP = 12;

interface BlastRadiusInput {
  key: EntityKey;
  spec: OperationSpec;
  graph: Graph;
  /** The operation's footprint from a context envelope: fills the VIA CALLS tier. */
  footprint?: OperationFootprint | undefined;
  /** Print the key under the plate's title; off where the page prints it already. */
  showKey?: boolean;
}

interface BlastSections {
  reads: Label[];
  writes: Label[];
  calls: Label[];
  /** Reached only through calls. */
  viaReads: Label[];
  viaWrites: Label[];
}

interface BlastRadiusGeometry extends Drawing {
  plate: Box;
  sections: BlastSections;
}

const without = (list: readonly EntityKey[] = [], drop: readonly EntityKey[] = []) => {
  const gone = new Set(drop.map(keyOf));
  return list.filter((k) => !gone.has(keyOf(k)));
};

export function layoutBlastRadius(
  { key, spec, graph, footprint, showKey = true }: BlastRadiusInput,
  measure: Measure,
): BlastRadiusGeometry {
  const labels: Label[] = [];
  const rects: Rect[] = [];
  const strokes: Stroke[] = [];
  const add = (label: Label) => {
    labels.push(label);
    return label;
  };
  const ref = (refKey: EntityKey, x: number, refY: number): Label =>
    add({
      box: { x, y: refY, w: refWidth(refKey, graph, measure), h: REF_H },
      content: { kind: 'ref', key: refKey },
    });

  const reads = spec.reads ?? [];
  const writes = spec.writes ?? [];
  const readsW = Math.max(SIDE, ...reads.map((k) => refWidth(k, graph, measure)));
  const writesW = Math.max(SIDE, ...writes.map((k) => refWidth(k, graph, measure)));
  const plateX = readsW + COLUMN_GAP;
  const writesX = plateX + PLATE + COLUMN_GAP;

  const detail = graph.get(key);
  const title = detail === undefined ? { text: keyOf(key), mono: true } : titleOf(detail.entity);
  const lines = wrap(
    title.text,
    title.mono ? 'mono' : 'strong',
    PLATE - 2 * PLATE_PAD - PLATE_ICON,
    measure,
  );
  const columnH = (rowCount: number) =>
    LINE.section + SECTION_GAP + rowCount * REF_H + Math.max(0, rowCount - 1) * REF_GAP;
  const id = showKey ? wrap(keyOf(key), 'mono-s', PLATE - 2 * PLATE_PAD, measure) : [];
  const plateContent =
    2 * PLATE_PAD +
    lines.length * REF_H +
    (id.length > 0 ? PLATE_ID_GAP + id.length * LINE['mono-s'] : 0);
  const plateH = Math.max(MIN_PLATE_H, plateContent, columnH(reads.length), columnH(writes.length));
  const plate: Box = { x: plateX, y: 0, w: PLATE, h: plateH };
  add({ box: plate, content: { kind: 'plate', key, lines, id } });

  // An empty side is left blank: a caption over nothing reads as missing data.
  const side = (keys: readonly EntityKey[], caption: string, edge: 'right' | 'left') => {
    if (keys.length === 0) {
      return [];
    }
    let y = (plateH - columnH(keys.length)) / 2;
    const label = textLabel(caption, 'section', 0, y, measure);
    label.box.x = edge === 'right' ? readsW - label.box.w : writesX;
    add(label);
    y += LINE.section + SECTION_GAP;
    return keys.map((refKey) => {
      const w = refWidth(refKey, graph, measure);
      const refLabel = ref(refKey, edge === 'right' ? readsW - w : writesX, y);
      const cy = y + REF_H / 2;
      if (edge === 'right') {
        const tip = { x: plateX - CLEAR, y: cy };
        strokes.push([{ x: readsW + CLEAR, y: cy }, tip], chevron(tip, 'right'));
      } else {
        const tip = { x: writesX - CLEAR, y: cy };
        strokes.push([{ x: plateX + PLATE + CLEAR, y: cy }, tip], chevron(tip, 'right'));
      }
      y += REF_H + REF_GAP;
      return refLabel;
    });
  };
  const sections: BlastSections = {
    reads: side(reads, 'Reads', 'right'),
    writes: side(writes, 'Writes', 'left'),
    calls: [],
    viaReads: [],
    viaWrites: [],
  };

  // Under the three columns: a section label in the lane, then what the calls reach.
  const right = Math.max(BLAST_WIDTH, writesX + writesW);
  const calls = [...(spec.calls ?? []), ...without(footprint?.transitive_calls, spec.calls)];
  const viaReads = without(footprint?.transitive_reads, reads);
  const viaWrites = without(footprint?.transitive_writes, writes);
  const viaCalls = 'Via calls';
  const lane = labelLane([viaCalls], measure);
  const refRow = (keys: readonly EntityKey[], x: number, rowY: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, rowY, right, INLINE_GAP, REF_H, ROW_GAP);
    const out = keys.map((k, i) => ref(k, points[i]?.x ?? x, points[i]?.y ?? rowY));
    return { out, bottom };
  };
  /** A sub-row: a note naming the list, then the list. */
  const named = (note: string, keys: readonly EntityKey[], rowY: number) => {
    const noteLabel = add(textLabel(note, 'note', lane, rowY, measure, { h: REF_H }));
    return refRow(keys, noteLabel.box.x + noteLabel.box.w + GAP, rowY);
  };

  let y = plateH + TIER_DY;
  add(textLabel(viaCalls, 'section', 0, y, measure, { h: REF_H }));
  if (calls.length + viaReads.length + viaWrites.length === 0) {
    add(textLabel('no calls declared', 'note', lane, y, measure, { h: REF_H }));
    y += REF_H + ROW_GAP;
  } else {
    if (calls.length > 0) {
      const subRow = named('calls', calls, y);
      sections.calls = subRow.out;
      y = subRow.bottom + ROW_GAP;
    }
    if (viaReads.length > 0) {
      const subRow = named('reads', viaReads, y);
      sections.viaReads = subRow.out;
      y = subRow.bottom + ROW_GAP;
    }
    if (viaWrites.length > 0) {
      const subRow = named('writes', viaWrites, y);
      sections.viaWrites = subRow.out;
      y = subRow.bottom + ROW_GAP;
    }
  }

  return {
    ...extent({ strokes, rects, labels }, BLAST_WIDTH),
    strokes,
    rects,
    labels,
    plate,
    sections,
  };
}
