import { clsx } from 'clsx';
import type { Rule, Severity } from '../ael/schema';
import { HazardSwatch } from './HazardSwatch';

interface RuleMarkProps {
  rule: Rule;
  severity: Severity;
  /** A waived finding: the mark struck through, tertiary. */
  waived?: boolean;
}

/**
 * Severity carried by form: an error gets a hazard swatch before it, a warning a 1.5px
 * ink outline. The rule code is the text; the severity is also named for assistive tech.
 */
export function RuleMark({ rule, severity, waived = false }: RuleMarkProps) {
  const tone = waived ? 'text-tertiary line-through' : 'text-ink';
  const label = `${severity}${waived ? ', waived' : ''}`;
  if (severity === 'error') {
    return (
      <span className="inline-flex items-center gap-1.5">
        <HazardSwatch waived={waived} />
        <span className={clsx('t-mono', tone)}>{rule}</span>
        <span className="sr-only"> ({label})</span>
      </span>
    );
  }
  return (
    <span
      className={clsx(
        't-mono inline-block px-1.5 outline-[1.5px] -outline-offset-[1.5px]',
        waived ? 'outline-tertiary outline-dashed' : 'outline-ink outline-solid',
        tone,
      )}
    >
      {rule}
      <span className="sr-only"> ({label})</span>
    </span>
  );
}
