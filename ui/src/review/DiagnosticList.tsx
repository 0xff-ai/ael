import type { CheckReport } from '../ael/schema';
import { RuleMark } from '../atoms';
import { DiagnosticCard, FindingLines, FixInCode, GovernedBy } from './DiagnosticCard';
import type { RuleGroup } from './diagnostics';
import { groupDiagnostics } from './diagnostics';
import { Section } from './parts';

/**
 * Every finding of a check, by rule category in registry order, then by rule: one RuleMark
 * per rule with the fix and governing decisions its findings share said once, each finding
 * compact under it. Waived findings come last, struck, with the change that waived them.
 * Escalation hints are left to the standalone DiagnosticCard. Renders nothing for a clean
 * check.
 */
export function DiagnosticList({ check }: { check: CheckReport }) {
  const { groups, waived } = groupDiagnostics(check);
  if (groups.length === 0 && waived.length === 0) {
    return null;
  }
  return (
    <div className="flex flex-col gap-6">
      {groups.map((diagnosticGroup) => (
        <Section key={diagnosticGroup.category} label={diagnosticGroup.category}>
          <div className="flex flex-col gap-5">
            {diagnosticGroup.rules.map((ruleGroup) => (
              <Rule key={ruleGroup.rule} group={ruleGroup} />
            ))}
          </div>
        </Section>
      ))}
      {waived.length > 0 && (
        <Section label="Waived">
          <div className="flex flex-col gap-5">
            {waived.map((waivedDiagnostic, i) => (
              <DiagnosticCard
                // biome-ignore lint/suspicious/noArrayIndexKey: the list is the engine's, never reordered
                key={i}
                diagnostic={waivedDiagnostic.diagnostic}
                waiver={waivedDiagnostic}
              />
            ))}
          </div>
        </Section>
      )}
    </div>
  );
}

function Rule({ group }: { group: RuleGroup }) {
  return (
    <article className="flex flex-col gap-1.5">
      <RuleMark rule={group.rule} severity={group.severity} />
      {group.fix !== undefined && <FixInCode text={group.fix} />}
      {group.governing !== undefined && <GovernedBy decisions={group.governing} />}
      <div className="mt-1.5 flex flex-col gap-3">
        {group.items.map((finding, i) => (
          // Findings repeat rule and entity (one per call site), so position is the identity.
          // biome-ignore lint/suspicious/noArrayIndexKey: the list is the engine's, never reordered
          <div key={i} className="flex flex-col gap-1.5">
            <FindingLines diagnostic={finding.d} />
            {finding.fix !== undefined && <FixInCode text={finding.fix} />}
            {finding.governing !== undefined && <GovernedBy decisions={finding.governing} />}
          </div>
        ))}
      </div>
    </article>
  );
}
