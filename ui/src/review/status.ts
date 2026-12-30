import type { CheckReport, Severity } from '../ael/schema';

/** What the status plate says about one check run. */
export type Status =
  | { kind: 'clean'; waived: number }
  /** Active findings per severity; at least one count is above zero. */
  | { kind: 'findings'; errors: number; warnings: number; waived: number }
  | { kind: 'readonly' };

export function statusOf(check: CheckReport): Status {
  switch (check.status) {
    case 'readonly_spec_blocked':
      return { kind: 'readonly' };
    case 'evaluated': {
      const waived = (check.waived ?? []).length;
      if (check.diagnostics.length === 0) {
        return { kind: 'clean', waived };
      }
      const of = (s: Severity) => check.diagnostics.filter((d) => d.severity === s).length;
      return { kind: 'findings', errors: of('error'), warnings: of('warning'), waived };
    }
  }
}
