import { Fragment } from 'react';
import type { Regime } from '../ael/schema';
import { Mono } from './text';

/** The regimes a guarantee is limited to, a line each. Any one is enough; none means it always holds. */
export function HoldsIn({ regimes }: { regimes: readonly Regime[] | undefined }) {
  if (regimes === undefined || regimes.length === 0) {
    return null;
  }
  return (
    <span className="flex flex-col gap-0.5">
      {regimes.map((regime, i) => (
        <span
          key={JSON.stringify(regime)}
          data-regime
          className="t-body wrap-anywhere text-secondary"
        >
          {i === 0 ? 'Holds only when' : 'or when'}{' '}
          {Object.entries(regime).map(([field, values], j) => (
            <Fragment key={field}>
              {j > 0 && ' and '}
              <Mono className="text-ink">{field}</Mono> is{' '}
              {values.map((value, valueIndex) => (
                <Fragment key={value}>
                  {valueIndex > 0 && (valueIndex === values.length - 1 ? ' or ' : ', ')}
                  <Mono className="text-ink">{value}</Mono>
                </Fragment>
              ))}
            </Fragment>
          ))}
        </span>
      ))}
    </span>
  );
}
