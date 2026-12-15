import type { CoverageSummary } from '../ael/schema';
import { Prose } from '../atoms';
import { coverageMeters } from './meter';
import { MeterBar } from './parts';

interface CoverageMeterProps {
  coverage: CoverageSummary;
  /** The check's `coverage_label`; the engine words it per language. */
  label?: string;
}

/** File ownership and explicit public-symbol anchoring bars; a spec-only workspace has neither. */
export function CoverageMeter({
  coverage,
  label = 'public source symbols explicitly anchored',
}: CoverageMeterProps) {
  const { files, symbols } = coverageMeters(coverage);
  if (files.fraction === undefined && symbols.fraction === undefined) {
    return <p className="t-note">No source code to measure.</p>;
  }
  return (
    <div className="flex flex-col gap-3">
      {files.fraction !== undefined && (
        <div className="flex flex-col gap-1.5">
          <p className="flex items-baseline gap-2">
            <span className="t-strong shrink-0 whitespace-nowrap tabular-nums">{files.text}</span>
            <Prose text="production files owned" className="t-label" />
          </p>
          <MeterBar fraction={files.fraction} />
        </div>
      )}
      {symbols.fraction !== undefined && (
        <div className="flex flex-col gap-1.5">
          <p className="flex items-baseline gap-2">
            <span className="t-strong shrink-0 whitespace-nowrap tabular-nums">{symbols.text}</span>
            <Prose text={label} className="t-label" />
          </p>
          <MeterBar fraction={symbols.fraction} />
        </div>
      )}
    </div>
  );
}
