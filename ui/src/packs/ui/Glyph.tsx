// A record's glyph: its shape is its pack, its fill is its lifecycle phase, its size its rank.
// One mark that reads the same in a table cell, an Explorer row, a margin note and a map card.
import type { Phase } from '../conventions';
import { rankNumber } from '../conventions';

const SHAPES = ['circle', 'diamond', 'square', 'triangle', 'hex'] as const;
export type Shape = (typeof SHAPES)[number];

/** Marks reserved for built-in packs, by slot (`OWN_SLOTS`): the same in every repository. */
const OWN: Readonly<Record<number, { shape: Shape; ink: string }>> = {
  // Work: hi-vis orange on the road-work sign's diamond.
  [-1]: { shape: 'diamond', ink: '--ael-work' },
};

/** Whether the slot is a built-in pack's own mark (Work's), which also gets its texture. */
export const ownMark = (ordinal: number): boolean => OWN[ordinal] !== undefined;

/** The shapes and inks any other pack takes by ordinal: the diamond is Work's. */
const PALETTE_SHAPES: readonly Shape[] = SHAPES.filter((s) => s !== 'diamond');

export const shapeOf = (ordinal: number): Shape =>
  OWN[ordinal]?.shape ?? PALETTE_SHAPES[ordinal % PALETTE_SHAPES.length] ?? 'circle';

/** The pack's ink, as a custom property's name (a canvas reads it so). */
export const packVar = (ordinal: number): string =>
  OWN[ordinal]?.ink ?? `--ael-pack-${(ordinal % 5) + 1}`;

/** The pack's ink, by slot. */
export const packInk = (ordinal: number): string => `var(${packVar(ordinal)})`;

/** The pack's name in its ink; an own mark's ink is for marks only, so its name stays in ink. */
export const packText = (ordinal: number): string =>
  OWN[ordinal] !== undefined
    ? 'text-ink'
    : (['text-pack-1', 'text-pack-2', 'text-pack-3', 'text-pack-4', 'text-pack-5'][ordinal % 5] ??
      '');

/** A rank's glyph size: the most urgent largest, a floor for the rest. */
export function rankSize(rank: string | undefined, base = 10): number {
  if (rank === undefined) return base;
  const n = rankNumber(rank);
  if (Number.isNaN(n)) return base;
  return n <= 0 ? base + 2 : n === 1 ? base : Math.max(7, base - 2);
}

function path(shape: Shape, s: number): string {
  const h = s / 2;
  switch (shape) {
    case 'circle':
      return `M ${h} 0.75 A ${h - 0.75} ${h - 0.75} 0 1 1 ${h} ${s - 0.75} A ${h - 0.75} ${h - 0.75} 0 1 1 ${h} 0.75 Z`;
    case 'diamond':
      return `M ${h} 0.5 L ${s - 0.5} ${h} L ${h} ${s - 0.5} L 0.5 ${h} Z`;
    case 'square':
      return `M 1 1 H ${s - 1} V ${s - 1} H 1 Z`;
    case 'triangle':
      return `M ${h} 0.75 L ${s - 0.5} ${s - 1} L 0.5 ${s - 1} Z`;
    case 'hex': {
      const q = s / 4;
      return `M ${q} 0.75 H ${s - q} L ${s - 0.5} ${h} L ${s - q} ${s - 0.75} H ${q} L 0.5 ${h} Z`;
    }
  }
}

export function Glyph({
  ordinal,
  phase = 'other',
  size = 10,
  muted = false,
  title,
  ink: override,
}: {
  ordinal: number;
  phase?: Phase;
  size?: number;
  /** Ranked low: the secondary tone. */
  muted?: boolean;
  title?: string;
  /** Draw in this ink instead of the pack's (on an inverted surface: `currentColor`). */
  ink?: string;
}) {
  const shape = shapeOf(ordinal);
  const d = path(shape, size);
  const ink = override ?? (phase === 'done' ? 'var(--ael-tertiary)' : packInk(ordinal));
  const id = `g${ordinal}${phase}${size}`;
  const solid = phase === 'open' || phase === 'other' || phase === 'done';
  return (
    <svg
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      className="shrink-0"
      style={{ opacity: muted ? 0.7 : 1 }}
      role={title === undefined ? undefined : 'img'}
      aria-hidden={title === undefined ? true : undefined}
      aria-label={title}
    >
      {phase === 'progress' && (
        <defs>
          <clipPath id={id}>
            <rect x={0} y={size / 2} width={size} height={size / 2} />
          </clipPath>
        </defs>
      )}
      <path
        d={d}
        fill={solid ? ink : 'none'}
        stroke={ink}
        strokeWidth={1.25}
        strokeDasharray={phase === 'deferred' ? '2 1.5' : undefined}
      />
      {phase === 'progress' && <path d={d} fill={ink} clipPath={`url(#${id})`} />}
      {phase === 'blocked' && (
        <path d={`M 1.5 ${size - 1.5} L ${size - 1.5} 1.5`} stroke={ink} strokeWidth={1.5} />
      )}
      {phase === 'done' && (
        <path
          d={`M ${size * 0.28} ${size * 0.52} L ${size * 0.45} ${size * 0.68} L ${size * 0.74} ${size * 0.36}`}
          fill="none"
          stroke="var(--ael-ground)"
          strokeWidth={1.4}
        />
      )}
    </svg>
  );
}
