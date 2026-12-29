import { keyOf } from '../ael/keys';
import type { OperationFootprint, ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { titleOf } from '../ael/title';
import { useScope } from '../atoms';
import { layoutBlastRadius } from './BlastRadius.layout';
import { DiagramHeader, Figure } from './Figure';
import { useMeasure } from './measure';

interface BlastRadiusProps {
  /** An operation entity. */
  operation: ShowEntityDetail;
  /** Its footprint from a context envelope; adds what its calls reach. */
  footprint?: OperationFootprint;
  /** The diagram's own title block; off where the page already names the entity. */
  header?: boolean;
}

/** What one operation reads, writes and sets off, resolved against the enclosing WorkspaceScope. */
export function BlastRadius({ operation, footprint, header = true }: BlastRadiusProps) {
  const { graph } = useScope();
  const measure = useMeasure();
  const { key } = operation.entity;
  const body = bodyOf(operation.entity.body);
  if (body.kind !== 'operation') {
    throw new Error(`BlastRadius drawn for ${keyOf(key)}`);
  }
  const geometry =
    measure === null
      ? null
      : layoutBlastRadius({ key, spec: body.spec, graph, footprint, showKey: header }, measure);
  return (
    <figure aria-label={`${titleOf(operation.entity).text} blast radius`}>
      {header && (
        <DiagramHeader kind="operation" title={titleOf(operation.entity).text} sub={keyOf(key)} />
      )}
      {geometry !== null && <Figure drawing={geometry} />}
    </figure>
  );
}
