import type {
  AgentDiagnostic,
  CheckReport,
  GoverningDecision,
  Rule,
  Severity,
  WaivedDiagnostic,
} from '../ael/schema';
import { RuleCategory } from '../ael/schema';

/** One finding of a rule group, with the guidance the group could not hoist. */
interface GroupedFinding {
  d: AgentDiagnostic;
  /** This finding's fix, when it differs from other findings of its rule. */
  fix?: string;
  /** This finding's governing decisions, when they differ from other findings of its rule. */
  governing?: GoverningDecision[];
}

/** Findings of one rule; guidance shared by all of them is said once. */
export interface RuleGroup {
  rule: Rule;
  severity: Severity;
  /** In the engine's order. */
  items: GroupedFinding[];
  /** The fix, when every finding has the same text. */
  fix?: string;
  /** The governing decisions, when every finding has the same ones. */
  governing?: GoverningDecision[];
}

interface DiagnosticGroup {
  category: RuleCategory;
  /** Rules in order of their first finding. */
  rules: RuleGroup[];
}

interface GroupedDiagnostics {
  /** Non-empty groups in registry category order: spec, arch, security, bind, drift, pin, verify, lint. */
  groups: DiagnosticGroup[];
  /** Findings an active change suppressed; shown after every group. */
  waived: WaivedDiagnostic[];
}

/** A rule ID's category is its prefix (`arch/forbidden-dep` -> `arch`). */
const categoryOf = (rule: Rule): RuleCategory => RuleCategory.parse(rule.split('/')[0]);

const same = <T>(values: T[]): boolean =>
  values.every((v) => JSON.stringify(v) === JSON.stringify(values[0]));

/**
 * Groups the findings of one rule. Callers pass a non-empty list; the rule and severity are
 * the first finding's (a rule has one severity).
 */
export function ruleGroup(findings: AgentDiagnostic[]): RuleGroup {
  const [first] = findings;
  if (first === undefined) {
    throw new Error('ruleGroup needs at least one finding');
  }
  const sharedFix = same(findings.map((d) => d.fix_in_code));
  const sharedGoverning = same(findings.map((d) => d.governing_decisions ?? null));
  return {
    rule: first.rule,
    severity: first.severity,
    fix: sharedFix ? first.fix_in_code : undefined,
    governing: sharedGoverning ? first.governing_decisions : undefined,
    items: findings.map((diagnostic) => ({
      d: diagnostic,
      fix: sharedFix ? undefined : diagnostic.fix_in_code,
      governing: sharedGoverning ? undefined : diagnostic.governing_decisions,
    })),
  };
}

export function groupDiagnostics(check: CheckReport): GroupedDiagnostics {
  const groups = RuleCategory.options
    .map((category) => {
      const inCategory = check.diagnostics.filter((d) => categoryOf(d.rule) === category);
      const rules = [...new Set(inCategory.map((d) => d.rule))];
      return {
        category,
        rules: rules.map((rule) => ruleGroup(inCategory.filter((d) => d.rule === rule))),
      };
    })
    .filter((g) => g.rules.length > 0);
  return { groups, waived: check.status === 'evaluated' ? (check.waived ?? []) : [] };
}
