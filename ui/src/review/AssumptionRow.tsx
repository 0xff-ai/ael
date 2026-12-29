import type { HistoryAssumption } from '../ael/schema';
import { Prose, Ref } from '../atoms';

/**
 * An assumption from a history report, or an assumption entity's body with its key: one block, its
 * rule down its left, what breaks if it fails nested inside it.
 */
export function AssumptionRow({ assumption }: { assumption: HistoryAssumption }) {
  return (
    <article className="flex flex-col gap-1.5 border-rail border-l pl-4">
      <div>
        <Ref entityKey={assumption.key} />
      </div>
      <Prose text={assumption.statement} />
      <div className="flex flex-col gap-0.5 border-resting border-l pl-3">
        <span className="t-label text-secondary">If broken</span>
        <Prose text={assumption.if_broken} />
      </div>
    </article>
  );
}
