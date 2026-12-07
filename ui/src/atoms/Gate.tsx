import type { ConfigGate } from '../ael/schema';
import { Ref } from './Ref';

/** A config gate: `when` + the config + its active values. */
export function Gate({ gate }: { gate: ConfigGate }) {
  return (
    <span className="inline-flex items-baseline gap-1.5">
      <span className="t-label">when</span>
      <Ref entityKey={gate.config} />
      <span className="inline-flex flex-wrap gap-x-1.5">
        {gate.any_of.map((v) => (
          <span key={v} className="t-mono-s">
            {v}
          </span>
        ))}
      </span>
    </span>
  );
}
