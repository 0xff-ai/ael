// Pure diff/health/pin mark types and formatting helpers shared across the atlas, chrome, and
// app layers without pulling React queries or router state into lower layers.
import type { AnchorPinKind } from './schema';
import type { Mark } from './search';

export type DiffMark = 'added' | 'amended' | 'renamed' | 'removed';

/** A diff mark as the one letter a row or card shows. */
export const DIFF_LETTER: Record<DiffMark, string> = {
  added: 'A',
  amended: 'M',
  renamed: 'R',
  removed: 'D',
};

export interface MarkData {
  on: ReadonlySet<Mark>;
  /** Unwaived findings per entity. */
  health?: ReadonlyMap<string, number>;
  diff?: ReadonlyMap<string, DiffMark>;
  /** Pin kinds over the entity's resolved anchors. */
  pinned?: ReadonlyMap<string, ReadonlySet<AnchorPinKind>>;
}

/** The marks on one entity, as words: what a rail row's glyphs and a heading's line say. */
export function marksOn(data: MarkData, key: string): string[] {
  const out: string[] = [];
  const findings = data.health?.get(key);
  if (findings !== undefined) {
    out.push(findings === 1 ? '1 finding' : `${findings} findings`);
  }
  const change = data.diff?.get(key);
  if (change !== undefined) {
    out.push(change);
  }
  const pins = data.pinned?.get(key);
  if (pins !== undefined) {
    out.push(`pinned: ${[...pins].join(', ')}`);
  }
  return out;
}
