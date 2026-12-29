import type { CoverageSummary } from '../ael/schema';
import { Prose } from '../atoms';
import { coverageMeter } from './meter';
import { MeterBar } from './parts';

interface CoverageMeterProps {
  coverage: CoverageSummary;
  /** The check's `coverage_label`; the engine words it per language. */
  label?: string;
}

/** Modelled public symbols over all public symbols, with a bar; a spec-only workspace has no bar. */
export function CoverageMeter({ coverage, label = 'public symbols modelled' }: CoverageMeterProps) {
  const meter = coverageMeter(coverage);
  if (meter.fraction === undefined) {
    return <p className="t-note">No source code to measure.</p>;
  }
  return (
    <div className="flex flex-col gap-1.5">
      <p className="flex items-baseline gap-2">
        <span className="t-strong shrink-0 whitespace-nowrap tabular-nums">{meter.text}</span>
        <Prose text={label} className="t-label" />
      </p>
      <MeterBar fraction={meter.fraction} />
    </div>
  );
}
