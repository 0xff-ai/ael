import { PreviewCard } from '@base-ui/react/preview-card';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { titleOf } from '../ael/title';
import { Prose, useScope } from '../atoms';
import { useCoarse } from '../theme/media';
import { DiagramHeader, Figure, place } from './Figure';
import type { Box } from './geometry';
import { useMeasure } from './measure';
import { layoutStateRail } from './StateRail.layout';

const PEEK_DELAY_MS = 250;

interface StateRailProps {
  /** A state entity; its `phases` and `transitions` are drawn. */
  state: ShowEntityDetail;
  /** The diagram's own title block; off where the page already names the entity. */
  header?: boolean;
}

/**
 * A state's lifecycle as a rail of stations, resolved against the enclosing WorkspaceScope. A
 * station peeks the statement of its phase, except on a touch screen, which has no hover.
 */
export function StateRail({ state, header = true }: StateRailProps) {
  const { graph } = useScope();
  const measure = useMeasure();
  const coarse = useCoarse();
  const body = bodyOf(state.entity.body);
  if (body.kind !== 'state') {
    throw new Error(`StateRail drawn for ${keyOf(state.entity.key)}`);
  }
  const geometry = measure === null ? null : layoutStateRail({ spec: body.spec, graph }, measure);
  const described = (body.spec.phases ?? []).filter((p) => p.statement !== undefined);
  return (
    <figure aria-label={`${titleOf(state.entity).text} states`}>
      {header && (
        <DiagramHeader
          kind="state"
          title={titleOf(state.entity).text}
          sub={keyOf(state.entity.key)}
        />
      )}
      {geometry !== null && (
        <Figure drawing={geometry}>
          {!coarse &&
            [...geometry.stations, ...geometry.offLine].map((station) => {
              const statement = described.find((p) => p.name === station.state)?.statement;
              return (
                statement !== undefined && (
                  <PhasePeek
                    key={station.state}
                    name={station.state}
                    statement={statement}
                    box={station.name}
                  />
                )
              );
            })}
        </Figure>
      )}
    </figure>
  );
}

/** The hover and focus target over a station's name. */
function PhasePeek({ name, statement, box }: { name: string; statement: string; box: Box }) {
  return (
    <PreviewCard.Root>
      <PreviewCard.Trigger
        delay={PEEK_DELAY_MS}
        render={
          <button
            type="button"
            aria-label={name}
            style={place(box)}
            className="focus-inset cursor-default border-b border-dotted border-tertiary"
          />
        }
      />
      <PreviewCard.Portal>
        <PreviewCard.Positioner
          side="bottom"
          align="center"
          sideOffset={6}
          collisionPadding={8}
          className="z-50"
        >
          <PreviewCard.Popup className="surface-popup motion-popup flex w-[300px] flex-col gap-1 p-3">
            <span className="t-strong">{name}</span>
            <p className="t-body">
              <Prose text={statement} />
            </p>
          </PreviewCard.Popup>
        </PreviewCard.Positioner>
      </PreviewCard.Portal>
    </PreviewCard.Root>
  );
}
