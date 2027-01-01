// An entity's code on its own page: every symbol with its lines at the page's full width, then what
// verifies it beside what nothing verifies.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import type { ShowEntityDetail } from '../ael/schema';
import { SectionLabel } from '../atoms';
import { Statements } from '../document/layout';
import { CodeTargets, VerifierTargets } from './CodeRows';

function Part({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section aria-label={label} data-section={label} className="flex min-w-0 flex-col gap-2">
      <h3 className="flex">
        <SectionLabel>{label}</SectionLabel>
      </h3>
      {children}
    </section>
  );
}

export function CodeSection({ detail }: { detail: ShowEntityDetail }) {
  const { code = [], verifiers = [], gaps = [] } = detail.impl_binding ?? {};
  const checked = verifiers.length > 0;
  const unchecked = gaps.length > 0;
  if (code.length === 0 && !checked && !unchecked) {
    return null;
  }
  return (
    <div className="@container flex flex-col gap-7">
      {code.length > 0 && (
        <Part label="Code">
          {/* The lines reach 20 past their column, to the edge of the page's text. */}
          <div className="pr-5">
            <CodeTargets detail={detail} source />
          </div>
        </Part>
      )}
      {(checked || unchecked) && (
        <div
          className={clsx(
            'grid gap-x-10 gap-y-7',
            checked && unchecked && '@min-[720px]:grid-cols-2',
          )}
        >
          {checked && (
            <Part label="Verified by">
              <VerifierTargets detail={detail} />
            </Part>
          )}
          {unchecked && (
            <Part label="Unverified gaps">
              <div className="max-w-[640px]">
                <Statements items={gaps.map((gap) => gap.reason)} />
              </div>
            </Part>
          )}
        </div>
      )}
    </div>
  );
}
