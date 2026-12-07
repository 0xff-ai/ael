// Blast radius: what one operation touches. Reads feed the operation plate from the left,
// writes leave it to the right; effects, gates and what its calls reach sit underneath.
import type { Graph } from '../ael/graph';
import { type EntityKey, keyOf } from '../ael/keys';
import type { Effect, OperationFootprint, OperationSpec } from '../ael/schema';
import { titleOf } from '../ael/title';
import type { StampTone } from '../atoms';
import {
  type Box,
  chevron,
  type Drawing,
  extent,
  flowRow,
  type Label,
  labelLane,
  REF_H,
  type Rect,
  refWidth,
  STAMP_H,
  type Stroke,
  stampWidth,
  textLabel,
  wrap,
} from './geometry';
import { LINE, type Measure } from './measure';

const BLAST_WIDTH = 640;

/** The operation fields the blast radius draws; a page showing it prints them nowhere else. */
export const BLAST_RADIUS_FIELDS = [
  'reads',
  'writes',
  'calls',
  'effects',
  'when',
] as const satisfies readonly (keyof OperationSpec)[];

const SIDE = 200;
const PLATE = 184;
const COLUMN_GAP = 28;
const PLATE_PAD = 12;
const PLATE_ICON = 18 + 8;
const PLATE_ID_GAP = 4;
const MIN_PLATE_H = 96;
const REF_GAP = 10;
const CAPS_GAP = 6;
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
  /** Direct and forbidden effect stamps. */
  effects: Label[];
  gates: Label[];
  calls: Label[];
  /** Reached only through calls. */
  viaReads: Label[];
  viaWrites: Label[];
  viaEffects: Label[];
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
  const add = (l: Label) => {
    labels.push(l);
    return l;
  };
  const ref = (k: EntityKey, x: number, y: number): Label =>
    add({
      box: { x, y, w: refWidth(k, graph, measure), h: REF_H },
      content: { kind: 'ref', key: k },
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
  const columnH = (n: number) => LINE.caps + CAPS_GAP + n * REF_H + Math.max(0, n - 1) * REF_GAP;
  const id = showKey ? wrap(keyOf(key), 'mono-s', PLATE - 2 * PLATE_PAD, measure) : [];
  const plateContent =
    2 * PLATE_PAD +
    lines.length * REF_H +
    (id.length > 0 ? PLATE_ID_GAP + id.length * LINE['mono-s'] : 0);
  const H = Math.max(MIN_PLATE_H, plateContent, columnH(reads.length), columnH(writes.length));
  const plate: Box = { x: plateX, y: 0, w: PLATE, h: H };
  add({ box: plate, content: { kind: 'plate', key, lines, id } });

  // An empty side is left blank: a caption over nothing reads as missing data.
  const side = (keys: readonly EntityKey[], caption: string, edge: 'right' | 'left') => {
    if (keys.length === 0) return [];
    let y = (H - columnH(keys.length)) / 2;
    const caps = textLabel(caption, 'caps', 0, y, measure);
    caps.box.x = edge === 'right' ? readsW - caps.box.w : writesX;
    add(caps);
    y += LINE.caps + CAPS_GAP;
    return keys.map((k) => {
      const w = refWidth(k, graph, measure);
      const l = ref(k, edge === 'right' ? readsW - w : writesX, y);
      const cy = y + REF_H / 2;
      if (edge === 'right') {
        const tip = { x: plateX - CLEAR, y: cy };
        strokes.push([{ x: readsW + CLEAR, y: cy }, tip], chevron(tip, 'right'));
      } else {
        const tip = { x: writesX - CLEAR, y: cy };
        strokes.push([{ x: plateX + PLATE + CLEAR, y: cy }, tip], chevron(tip, 'right'));
      }
      y += REF_H + REF_GAP;
      return l;
    });
  };
  const sections: BlastSections = {
    reads: side(reads, 'Reads', 'right'),
    writes: side(writes, 'Writes', 'left'),
    effects: [],
    gates: [],
    calls: [],
    viaReads: [],
    viaWrites: [],
    viaEffects: [],
  };

  // Tiers under the three columns: a caps label in the lane, then the tier's content.
  const right = Math.max(BLAST_WIDTH, writesX + writesW);
  const directEffects = spec.effects?.has ?? [];
  const calls = [...(spec.calls ?? []), ...without(footprint?.transitive_calls, spec.calls)];
  const viaReads = without(footprint?.transitive_reads, reads);
  const viaWrites = without(footprint?.transitive_writes, writes);
  const viaEffects = (footprint?.transitive_effects ?? []).filter(
    (e) => !directEffects.includes(e),
  );
  const gates = spec.when ?? [];
  const hasEffects = directEffects.length > 0 || (spec.effects?.forbids ?? []).length > 0;
  const tiers = ['Effects', 'Gated by', 'Via calls'].filter(
    (t) =>
      (t === 'Effects' && hasEffects) ||
      (t === 'Gated by' && gates.length > 0) ||
      t === 'Via calls',
  );
  const lane = labelLane(tiers, measure);

  const stampRow = (effects: { e: Effect; tone: StampTone }[], x: number, y: number) => {
    const widths = effects.map(({ e }) => stampWidth(e, measure));
    const { points, bottom } = flowRow(widths, x, y, right, GAP, STAMP_H, ROW_GAP);
    const out = effects.map(({ e, tone }, i) =>
      add({
        box: { x: points[i]?.x ?? x, y: points[i]?.y ?? y, w: widths[i] ?? 0, h: STAMP_H },
        content: { kind: 'stamp', text: e, tone },
      }),
    );
    return { out, bottom };
  };
  const refRow = (keys: readonly EntityKey[], x: number, y: number) => {
    const widths = keys.map((k) => refWidth(k, graph, measure));
    const { points, bottom } = flowRow(widths, x, y, right, INLINE_GAP, REF_H, ROW_GAP);
    const out = keys.map((k, i) => ref(k, points[i]?.x ?? x, points[i]?.y ?? y));
    return { out, bottom };
  };
  /** A sub-row: a note naming the list, then the list. */
  const named = <T>(
    note: string,
    items: T,
    x: number,
    y: number,
    row: (items: T, x: number, y: number) => { out: Label[]; bottom: number },
  ) => {
    const n = add(textLabel(note, 'note', x, y, measure, { h: REF_H }));
    return row(items, n.box.x + n.box.w + GAP, y);
  };

  let y = H + TIER_DY;
  for (const tier of tiers) {
    add(textLabel(tier, 'caps', 0, y, measure, { h: REF_H }));
    if (tier === 'Effects') {
      const { out, bottom } = stampRow(
        [
          ...directEffects.map((e) => ({ e, tone: 'direct' as const })),
          ...(spec.effects?.forbids ?? []).map((e) => ({ e, tone: 'forbidden' as const })),
        ],
        lane,
        y,
      );
      sections.effects = out;
      y = bottom + ROW_GAP;
    } else if (tier === 'Gated by') {
      for (const gate of gates) {
        const config = ref(gate.config, lane, y);
        const values = add(
          textLabel(gate.any_of.join(', '), 'note', config.box.x + config.box.w + GAP, y, measure, {
            h: REF_H,
          }),
        );
        sections.gates.push(config, values);
        y += REF_H + ROW_GAP;
      }
    } else if (calls.length + viaReads.length + viaWrites.length + viaEffects.length === 0) {
      add(textLabel('no calls declared', 'note', lane, y, measure, { h: REF_H }));
      y += REF_H + ROW_GAP;
    } else {
      if (calls.length > 0) {
        const r = named('calls', calls, lane, y, refRow);
        sections.calls = r.out;
        y = r.bottom + ROW_GAP;
      }
      if (viaReads.length > 0) {
        const r = named('reads', viaReads, lane, y, refRow);
        sections.viaReads = r.out;
        y = r.bottom + ROW_GAP;
      }
      if (viaWrites.length > 0) {
        const r = named('writes', viaWrites, lane, y, refRow);
        sections.viaWrites = r.out;
        y = r.bottom + ROW_GAP;
      }
      if (viaEffects.length > 0) {
        const r = named(
          'effects',
          viaEffects.map((e) => ({ e, tone: 'inherited' as const })),
          lane,
          y,
          stampRow,
        );
        sections.viaEffects = r.out;
        y = r.bottom + ROW_GAP;
      }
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
