import { keyOf } from '../ael/keys';
import type { Change, UnusedWaiver } from '../ael/schema';
import { Prose, Stamp } from '../atoms';
import { Lane, Refs } from './parts';
import { isUnused } from './waivers';

interface ChangeEnvelopeProps {
  change: Change;
  /** The check's `unused_waivers`: waivers of this change found there get a Stamp `UNUSED`. */
  unused?: UnusedWaiver[];
}

/** An active change: a 1.5px ink outline around what it deprecates, why, and what it waives. */
export function ChangeEnvelope({ change, unused = [] }: ChangeEnvelopeProps) {
  return (
    <section className="flex max-w-[640px] flex-col gap-1.5 p-3 outline-[1.5px] -outline-offset-[1.5px] outline-solid outline-ink">
      <h3 className="t-strong" title={change.id}>
        {change.title}
      </h3>
      <Prose text={change.statement} />
      {change.description !== undefined && <Prose text={change.description} />}
      <Prose text={change.rationale} />
      <div className="mt-1.5 flex flex-col gap-1.5">
        <Lane label="Base">
          <span className="t-mono">{change.base}</span>
        </Lane>
        {change.deprecates.length > 0 && (
          <Lane label="Deprecates">
            <Refs keys={change.deprecates} />
          </Lane>
        )}
        {change.motivated_by.length > 0 && (
          <Lane label="Motivated by">
            <Refs keys={change.motivated_by} />
          </Lane>
        )}
        {change.waivers.length > 0 && (
          <Lane label="Waivers">
            <ul className="flex flex-col gap-3">
              {change.waivers.map((w) => (
                <li key={`${w.rule} ${w.scope.map(keyOf).join(' ')}`}>
                  <div className="flex flex-wrap items-center gap-x-3">
                    <span className="t-mono">{w.rule}</span>
                    {isUnused(change.id, w, unused) && <Stamp tone="direct">unused</Stamp>}
                  </div>
                  <Refs keys={w.scope} />
                  <Prose text={w.reason} />
                </li>
              ))}
            </ul>
          </Lane>
        )}
      </div>
    </section>
  );
}
