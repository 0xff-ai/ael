import { CheckCircleIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { CheckReport } from '../ael/schema';
import { HazardSwatch } from '../atoms';
import { statusOf } from './status';

/** `1 error`, `2 errors`. */
const countOf = (n: number, noun: string): string => `${n} ${noun}${n === 1 ? '' : 's'}`;

interface StatusPlateProps {
  check: CheckReport;
  /** One line in on-bar colours, for the top bar. */
  compact?: boolean;
  /** Narrowest top bar: an icon when clean, counts when not, short band labels. */
  tiny?: boolean;
}

/**
 * The outcome of a check in one line. Severity is carried by form: errors on a hazard stripe,
 * warnings in an ink outline, clean as plain text with a check-circle. A read-only spec is a
 * full-width hazard band with a label plate inset.
 */
export function StatusPlate({ check, compact = false, tiny = false }: StatusPlateProps) {
  const status = statusOf(check);
  const ink = compact ? 'text-on-bar' : 'text-ink';
  // Tiny plates print bare counts; the words go to the tooltip.
  const tally = (n: number, noun: string) => (tiny ? String(n) : countOf(n, noun));
  switch (status.kind) {
    case 'readonly':
      return compact ? (
        <BarBand label={tiny ? 'Read-only' : 'Spec is read-only'} />
      ) : (
        <Band label="Spec is read-only" />
      );
    case 'clean':
      return (
        <p className="flex items-center gap-1.5 whitespace-nowrap">
          <CheckCircleIcon
            size={16}
            className={compact ? 'text-on-bar-secondary' : 'text-secondary'}
            aria-hidden
          />
          <span className={tiny ? 'sr-only' : clsx('t-body', ink)}>All rules pass</span>
          {!tiny && <Waived count={status.waived} compact={compact} />}
        </p>
      );
    case 'findings': {
      const { errors, warnings } = status;
      const words = [
        ...(errors > 0 ? [countOf(errors, 'error')] : []),
        ...(warnings > 0 ? [countOf(warnings, 'warning')] : []),
      ];
      return (
        <p
          className="flex items-center gap-2 whitespace-nowrap"
          title={tiny ? words.join(', ') : undefined}
        >
          {errors > 0 && (
            <span className="flex items-center gap-1.5">
              <HazardSwatch onBar={compact} />
              <span className={clsx('t-strong tabular-nums', ink)}>{tally(errors, 'error')}</span>
            </span>
          )}
          {warnings > 0 && (
            <span
              className={clsx(
                't-strong px-1.5 tabular-nums outline-[1.5px] -outline-offset-[1.5px] outline-solid',
                compact ? 'text-on-bar outline-on-bar' : 'text-ink outline-ink',
              )}
            >
              {tally(warnings, 'warning')}
            </span>
          )}
          {!tiny && <Waived count={status.waived} compact={compact} />}
        </p>
      );
    }
  }
}

function Waived({ count, compact }: { count: number; compact: boolean }) {
  if (count === 0) {
    return null;
  }
  return (
    <span className={clsx('t-note tabular-nums', compact && 'text-on-bar-secondary')}>
      {count} waived
    </span>
  );
}

/** The loudest thing in the app: stripe edge to edge, an ink-on-ground plate inset. */
function Band({ label }: { label: string }) {
  return (
    <div role="status" className="hazard w-full px-3 py-3">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5 bg-ground px-3 py-2">
        <span className="t-section text-ink">{label}</span>
      </div>
    </div>
  );
}

function BarBand({ label }: { label: string }) {
  return (
    <div role="status" className="hazard-on-bar px-1.5 py-1">
      <span className="t-section block bg-on-bar px-1.5 text-bar">{label}</span>
    </div>
  );
}
