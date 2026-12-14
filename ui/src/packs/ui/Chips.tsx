// The small marks a record's facts wear: its phase (a coloured fill), its rank (an ink scale),
// its pack (its glyph), its identifier. Colour carries a role, never a value's name: a pack
// calling its states anything gets the same three phase inks and the greys for the rest.
import type { Phase } from '../conventions';
import { rankNumber } from '../conventions';
import type { Pack, PackRow } from '../model';
import { Glyph, packText, rankSize } from './Glyph';

const PHASE_INK: Record<Phase, string> = {
  progress: 'text-phase-progress',
  open: 'text-phase-open',
  blocked: 'text-phase-blocked',
  proposed: 'text-secondary',
  deferred: 'text-tertiary',
  done: 'text-tertiary',
  other: 'text-secondary',
};

const CHIP = 't-mono-s inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap px-1';

/** A lifecycle value: the pack's glyph in its phase's fill, the word in the phase's ink. */
export function PhaseChip({ pack, value, phase }: { pack: Pack; value: string; phase: Phase }) {
  return (
    <span className={`${CHIP} ${PHASE_INK[phase]}`}>
      <Glyph ordinal={pack.ordinal} phase={phase} size={9} />
      {value}
    </span>
  );
}

/** A rank: the most urgent inverted, the next outlined in ink, the rest in the greys. */
export function RankChip({ value }: { value: string }) {
  const n = rankNumber(value);
  const tone =
    n <= 0
      ? 'bg-invert text-on-invert'
      : n === 1
        ? 'border border-ink text-ink'
        : n === 2
          ? 'border border-resting text-secondary'
          : 'border border-resting text-tertiary';
  return <span className={`${CHIP} ${tone}`}>{value}</span>;
}

/** Any other short value: outlined, quiet. */
export function ValueChip({
  value,
  strong = false,
  tone,
}: {
  value: string;
  strong?: boolean;
  /** A small enum's value ordinal: a categorical mark before the word. */
  tone?: number;
}) {
  return (
    <span className={`${CHIP} border border-resting ${strong ? 'text-ink' : 'text-secondary'}`}>
      {tone !== undefined && (
        <span
          aria-hidden
          className="size-1.5 shrink-0"
          style={{ background: `var(--ael-cat-${(tone % 5) + 1})` }}
        />
      )}
      {value}
    </span>
  );
}

/** Enums this small get a categorical tone per value; larger ones stay quiet. */
const TONED_MAX = 6;

/** The pack's name in its ink, behind its glyph. */
export function PackChip({ pack }: { pack: Pack }) {
  return (
    <span className={`${CHIP} ${packText(pack.ordinal)}`}>
      <Glyph ordinal={pack.ordinal} size={9} />
      {pack.id}
    </span>
  );
}

/** The record's glyph at its rank's size. */
export function RowGlyph({ pack, row, base = 10 }: { pack: Pack; row: PackRow; base?: number }) {
  const n = row.rank === undefined ? Number.NaN : rankNumber(row.rank);
  return (
    <Glyph
      ordinal={pack.ordinal}
      phase={row.phase}
      size={rankSize(row.rank, base)}
      muted={!Number.isNaN(n) && n >= 2}
    />
  );
}

/** The visible identifier: an own id in ink, a target-derived one in the secondary ink. */
export function RecordId({ row, className = '' }: { row: PackRow; className?: string }) {
  return (
    <span
      className={`t-mono-s block min-w-0 max-w-[180px] truncate ${row.named ? 'text-ink' : 'text-secondary'} ${className}`}
      title={row.named ? row.id : `${row.schema} on ${row.id}`}
    >
      {row.id}
    </span>
  );
}

/** A field's value as a chip, by what the pack says the field is. */
export function FieldChip({ pack, row, field }: { pack: Pack; row: PackRow; field: string }) {
  const v = row.values[field];
  if (v === undefined) return null;
  if (field === pack.lifecycle && typeof v === 'string') {
    return <PhaseChip pack={pack} value={v} phase={row.phase} />;
  }
  if (field === pack.rank && typeof v === 'string') return <RankChip value={v} />;
  if (Array.isArray(v)) {
    return (
      <span className="flex flex-wrap gap-1">
        {v.map((x) => (
          <ValueChip key={x} value={x} />
        ))}
      </span>
    );
  }
  const info = pack.fields.find((f) => f.name === field);
  const at = info?.type === 'enum' ? info.values.indexOf(String(v)) : -1;
  const toned = info !== undefined && info.values.length <= TONED_MAX && at >= 0;
  return <ValueChip value={String(v)} {...(toned ? { tone: at } : {})} />;
}
