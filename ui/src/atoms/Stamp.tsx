import { clsx } from 'clsx';
import type { ReactNode } from 'react';

export type StampTone = 'direct' | 'inherited' | 'forbidden';

const TONE: Record<StampTone, string> = {
  direct: 'border-solid border-ink text-ink',
  inherited: 'border-dashed border-secondary text-secondary',
  forbidden: 'border-solid border-secondary text-secondary line-through',
};

/** A boxed mono tag (`PINNED`, `DIRTY`, `BREAKING`). Text comes from the engine or the spec. */
export function Stamp({ tone, children }: { tone: StampTone; children: ReactNode }) {
  return (
    <span
      className={clsx(
        'inline-block border-[1.5px] px-[6px] py-px font-mono text-[11px] leading-4 uppercase',
        TONE[tone],
      )}
    >
      {children}
    </span>
  );
}
