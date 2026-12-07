import { keyOf } from '../ael/keys';
import { bodyOf, type ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { useScope } from '../atoms';
import { DiagramHeader, Figure } from './Figure';
import { layoutFlowLine } from './FlowLine.layout';
import { useMeasure } from './measure';

interface FlowLineProps {
  /** A flow entity. */
  flow: ShowEntityDetail;
  /** The diagram's own title block; off where the page already names the entity. */
  header?: boolean;
}

/** A flow's steps on one vertical line, resolved against the enclosing WorkspaceScope. */
export function FlowLine({ flow, header = true }: FlowLineProps) {
  const { graph } = useScope();
  const measure = useMeasure();
  const body = bodyOf(flow.entity.body);
  if (body.kind !== 'flow') throw new Error(`FlowLine drawn for ${keyOf(flow.entity.key)}`);
  const geometry = measure === null ? null : layoutFlowLine({ spec: body.spec, graph }, measure);
  return (
    <figure aria-label={`${titleOf(flow.entity).text} steps`}>
      {header && (
        <DiagramHeader
          kind="flow"
          title={titleOf(flow.entity).text}
          sub={keyOf(flow.entity.key)}
          aside={body.spec.mode}
        />
      )}
      {geometry !== null && <Figure drawing={geometry} />}
    </figure>
  );
}
