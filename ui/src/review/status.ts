import type { CheckReport, Severity } from '../ael/schema';

/** What the status plate says about one check run. */
export type Status =
  | { kind: 'clean'; waived: number }
  /** Each part is absent when its count is zero; at least one is present. */
  | { kind: 'findings'; errors?: string; warnings?: string; waived: number }
  | { kind: 'readonly' };

/** `1 error`, `2 errors`; undefined for zero, so a plate never says `0 warnings`. */
const countOf = (n: number, noun: string): string | undefined =>
  n === 0 ? undefined : `${n} ${noun}${n === 1 ? '' : 's'}`;

export function statusOf(check: CheckReport): Status {
  switch (check.status) {
    case 'readonly_spec_blocked':
      return { kind: 'readonly' };
    case 'evaluated': {
      const waived = (check.waived ?? []).length;
      if (check.diagnostics.length === 0) return { kind: 'clean', waived };
      const of = (s: Severity) => check.diagnostics.filter((d) => d.severity === s).length;
      return {
        kind: 'findings',
        errors: countOf(of('error'), 'error'),
        warnings: countOf(of('warning'), 'warning'),
        waived,
      };
    }
  }
}
