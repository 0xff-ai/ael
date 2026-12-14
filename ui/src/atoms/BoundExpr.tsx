import { type Bound, bodyOf, type ParsedBound } from '../ael/schema';
import { Ref } from './Ref';
import { useScope } from './scope';
import { Note } from './text';

const OP: Record<Bound['op'], string> = { '<=': '≤', '<': '<', '>=': '≥', '>': '>', '==': '=' };

/** Raw bounds need the graph to supply the measure's unit. */
export function BoundExpr({ bound }: { bound: Bound & Pick<ParsedBound, 'unit'> }) {
  const { graph } = useScope();
  const measure = graph.get(bound.measure)?.entity.body;
  const body = measure === undefined ? undefined : bodyOf(measure);
  const unit = bound.unit ?? (body?.kind === 'measure' ? body.spec.unit : '');
  return (
    <span className="inline-flex flex-col">
      <span className="inline-flex items-baseline gap-1.5">
        <Ref entityKey={bound.measure} />
        <span className="t-mono">
          {OP[bound.op]} {bound.limit}
          {unit === '' ? '' : ` ${unit}`}
        </span>
      </span>
      {bound.workload !== undefined && <Note>{bound.workload}</Note>}
    </span>
  );
}
