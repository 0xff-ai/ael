import { CaretRightIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { useState } from 'react';
import type { DecisionSpec, GoverningDecision } from '../ael/schema';
import { Prose, Ref } from '../atoms';
import { Refs, RejectedList } from './parts';

interface DecisionCardProps {
  /** A history report's or a diagnostic's governing decision, or a decision entity's body with its key. */
  decision: GoverningDecision & Pick<DecisionSpec, 'assumes'>;
}

/**
 * A decision as one block, its rule down its left: what was chosen and why, the assumptions it
 * rests on, and the alternatives it rejected, folded inside it until asked for.
 */
export function DecisionCard({ decision }: DecisionCardProps) {
  const { key, statement, rationale, rejected_alternatives = {}, assumes = [] } = decision;
  const rejected = Object.keys(rejected_alternatives).length;
  const [open, setOpen] = useState(false);
  return (
    <article className="flex flex-col gap-1.5 border-rail border-l pl-4">
      <Ref entityKey={key} />
      <Prose text={statement} />
      <Prose text={rationale} className="t-body text-secondary" />
      {assumes.length > 0 && (
        <p className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <span className="t-label text-secondary">Assumes</span>
          <Refs keys={assumes} />
        </p>
      )}
      {rejected > 0 && (
        <div className="flex flex-col gap-1.5 pt-0.5">
          <button
            type="button"
            aria-expanded={open}
            onClick={() => setOpen((o) => !o)}
            className="t-label flex items-center gap-1 self-start text-secondary hover:text-ink pointer-coarse:h-10"
          >
            <CaretRightIcon
              size={10}
              aria-hidden
              className={clsx(
                'shrink-0 transition-transform duration-150 motion-reduce:transition-none',
                open && 'rotate-90',
              )}
            />
            {rejected === 1 ? '1 rejected alternative' : `${rejected} rejected alternatives`}
          </button>
          {open && (
            <div className="border-resting border-l pl-3 transition-[opacity,translate] duration-150 ease-out starting:-translate-y-1 starting:opacity-0 motion-reduce:transition-none">
              <RejectedList rejected={rejected_alternatives} />
            </div>
          )}
        </div>
      )}
    </article>
  );
}
