import { keyOf } from '../ael/keys';
import { bodyOf, type ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { useScope } from '../atoms';
import { DiagramHeader, Figure } from './Figure';
import { useMeasure } from './measure';
import { layoutStateRail } from './StateRail.layout';

interface StateRailProps {
  /** A state entity; its `states` and `transitions` are drawn. */
  state: ShowEntityDetail;
  /** The diagram's own title block; off where the page already names the entity. */
  header?: boolean;
}

/** A state's lifecycle as a rail of stations, resolved against the enclosing WorkspaceScope. */
export function StateRail({ state, header = true }: StateRailProps) {
  const { graph } = useScope();
  const measure = useMeasure();
  const body = bodyOf(state.entity.body);
  if (body.kind !== 'state') throw new Error(`StateRail drawn for ${keyOf(state.entity.key)}`);
  const geometry = measure === null ? null : layoutStateRail({ spec: body.spec, graph }, measure);
  return (
    <figure aria-label={`${titleOf(state.entity).text} states`}>
      {header && (
        <DiagramHeader
          kind="state"
          title={titleOf(state.entity).text}
          sub={keyOf(state.entity.key)}
        />
      )}
      {geometry !== null && <Figure drawing={geometry} />}
    </figure>
  );
}
