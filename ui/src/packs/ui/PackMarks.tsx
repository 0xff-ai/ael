// An entity's pack marks: one glyph per pack whose records name it, in the most pressing phase
// among them, for the Explorer's rows.
import { PHASE_ORDER, type Phase } from '../conventions';
import type { Packs } from '../model';
import { Glyph } from './Glyph';
import { usePacks } from './RecordDetail';

/** Per pack naming `entity`: its ordinal and the most pressing phase among its records. */
export function packMarksOf(
  packs: Packs,
  entity: string,
): { pack: string; ordinal: number; phase: Phase }[] {
  const by = new Map<string, Phase>();
  for (const row of packs.rowsFor(entity)) {
    const had = by.get(row.pack);
    if (had === undefined || PHASE_ORDER.indexOf(row.phase) < PHASE_ORDER.indexOf(had)) {
      by.set(row.pack, row.phase);
    }
  }
  return [...by].flatMap(([pack, phase]) => {
    const p = packs.get(pack);
    return p === undefined ? [] : [{ pack, ordinal: p.ordinal, phase }];
  });
}

export function PackMarks({ entity, current = false }: { entity: string; current?: boolean }) {
  const marks = packMarksOf(usePacks(), entity);
  if (marks.length === 0) return null;
  return (
    <span
      className="flex shrink-0 items-center gap-0.5"
      title={marks.map((m) => m.pack).join(', ')}
    >
      {marks.map((m) => (
        <Glyph
          key={m.pack}
          ordinal={m.ordinal}
          phase={m.phase}
          size={8}
          ink={current ? 'currentColor' : undefined}
        />
      ))}
    </span>
  );
}
