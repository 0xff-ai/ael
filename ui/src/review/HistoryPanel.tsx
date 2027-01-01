import type { ReactNode } from 'react';
import type { HistoryChange, HistoryReport, ParsedTradeoff } from '../ael/schema';
import { Prose, Stamp } from '../atoms';
import { AssumptionRow } from './AssumptionRow';
import { DecisionCard } from './DecisionCard';
import { historyParts } from './history';
import { ProvenanceLedger } from './ProvenanceLedger';
import { Lane, Section } from './parts';

interface HistoryPanelProps {
  history: HistoryReport;
  /** Draws a tradeoff (the app passes TradeoffBeam). */
  renderTradeoff: (tradeoff: ParsedTradeoff) => ReactNode;
  /**
   * The entities (canonical keys) the entity's page already shows in full; the panel leaves them
   * out, as it leaves out the statement, description and rationale the page prints.
   */
  shown: readonly string[];
  /** Set over the Git history, after everything the spec says. */
  children?: ReactNode;
}

/** Why an entity is the way it is: governing decisions, tradeoffs, assumptions, active changes, history. */
export function HistoryPanel({ history, renderTradeoff, shown, children }: HistoryPanelProps) {
  const { decisions, tradeoffs, assumptions, changes } = historyParts(history, shown);
  return (
    <div className="flex flex-col gap-7">
      {decisions.length > 0 && (
        <Section label="Decisions">
          <div className="flex flex-col gap-5">
            {decisions.map((decision) => (
              <DecisionCard key={decision.key.id} decision={decision} />
            ))}
          </div>
        </Section>
      )}
      {tradeoffs.length > 0 && (
        <Section label="Tradeoffs">
          <div className="flex flex-col gap-5">
            {tradeoffs.map((tradeoff) => (
              <div key={tradeoff.key.id}>{renderTradeoff(tradeoff)}</div>
            ))}
          </div>
        </Section>
      )}
      {assumptions.length > 0 && (
        <Section label="Assumptions">
          <div className="flex flex-col gap-5">
            {assumptions.map((assumption) => (
              <AssumptionRow key={assumption.key.id} assumption={assumption} />
            ))}
          </div>
        </Section>
      )}
      {changes.length > 0 && (
        <Section label="Active changes">
          <div className="flex flex-col gap-5">
            {changes.map((change) => (
              <ActiveChange key={change.id} change={change} />
            ))}
          </div>
        </Section>
      )}
      {children}
      <ProvenanceLedger git={history.git} id={history.entity.id} label="History" />
    </div>
  );
}

/** A change that touches this entity, and how (deprecated, motivated by, waived). */
function ActiveChange({ change }: { change: HistoryChange }) {
  return (
    <article className="flex flex-col gap-1.5">
      <div className="flex flex-wrap items-center gap-x-3">
        <h3 className="t-strong" title={change.id}>
          {change.title}
        </h3>
        {change.relations.map((relation) => (
          <Stamp key={relation} tone="direct">
            {relation.replace('_', ' ')}
          </Stamp>
        ))}
      </div>
      <Lane>
        <Prose text={change.statement} />
        <Prose text={change.rationale} />
      </Lane>
      <Lane label="Base">
        <span className="t-mono">{change.base}</span>
      </Lane>
    </article>
  );
}
