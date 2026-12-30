import type {
  AgentDiagnostic,
  Diagnostic,
  GoverningDecision,
  WaivedDiagnostic,
} from '../ael/schema';
import { Anchor, Prose, Ref, RuleMark } from '../atoms';
import { Lane } from './parts';

interface DiagnosticCardProps {
  /** A check finding, or a plain diagnostic (waived findings, diff drift) without guidance. */
  diagnostic: AgentDiagnostic | Diagnostic;
  /** The change that waived this finding: the mark is struck and the reason shown. */
  waiver?: Pick<WaivedDiagnostic, 'change_id' | 'reason'>;
}

/**
 * One finding as a block, not a box: the RuleMark on the first line, everything else on the
 * 96px label lane under it.
 */
export function DiagnosticCard({ diagnostic, waiver }: DiagnosticCardProps) {
  const guidance = 'fix_in_code' in diagnostic ? diagnostic : undefined;
  return (
    <article className="flex flex-col gap-1.5">
      <div className="flex items-center gap-3">
        <RuleMark
          rule={diagnostic.rule}
          severity={diagnostic.severity}
          waived={waiver !== undefined}
        />
      </div>
      <FindingLines diagnostic={diagnostic} muted={waiver !== undefined} />
      {waiver !== undefined && (
        <Lane label="Waived by">
          <span className="t-mono">{waiver.change_id}</span>
          <Prose text={waiver.reason} />
        </Lane>
      )}
      {guidance?.governing_decisions !== undefined && (
        <GovernedBy decisions={guidance.governing_decisions} />
      )}
      {guidance !== undefined && (
        <>
          <FixInCode text={guidance.fix_in_code} />
          <Lane label="Escalate">
            <Prose text={guidance.escalate_hint} className="t-note" />
          </Lane>
        </>
      )}
    </article>
  );
}

/** What a finding says and where: message, then the entity Ref and the location on one line. */
export function FindingLines({
  diagnostic,
  muted = false,
}: {
  diagnostic: Diagnostic;
  muted?: boolean;
}) {
  return (
    <Lane>
      <Prose text={diagnostic.message} className={muted ? 't-body text-secondary' : 't-body'} />
      {(diagnostic.entity !== null || diagnostic.loc !== null) && (
        <div className="flex flex-wrap items-baseline gap-x-3">
          {diagnostic.entity !== null && <Ref entityKey={diagnostic.entity} />}
          {diagnostic.loc !== null && (
            <Anchor
              state="clean"
              file={diagnostic.loc.file}
              start={diagnostic.loc.line}
              end={diagnostic.loc.line}
            />
          )}
        </div>
      )}
    </Lane>
  );
}

export const FixInCode = ({ text }: { text: string }) => (
  <Lane label="Fix in code">
    <Prose text={text} />
  </Lane>
);

/** Governing decisions, compact: what was chosen and the alternatives not to re-propose. */
export function GovernedBy({ decisions }: { decisions: GoverningDecision[] }) {
  return (
    <Lane label="Decisions">
      {decisions.map((decision) => {
        const rejected = Object.keys(decision.rejected_alternatives ?? {});
        return (
          <div key={decision.key.id} className="flex flex-col">
            <Ref entityKey={decision.key} />
            <Prose text={decision.statement} />
            {rejected.length > 0 && (
              <span className="flex flex-wrap gap-x-3">
                {rejected.map((name) => (
                  <span key={name} className="t-mono-s line-through">
                    {name}
                  </span>
                ))}
              </span>
            )}
          </div>
        );
      })}
    </Lane>
  );
}
