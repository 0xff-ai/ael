import { PreviewCard } from '@base-ui/react/preview-card';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ComponentPropsWithRef, MouseEvent } from 'react';
import type { EntityKey } from '../ael/keys';
import { keyOf, layerOf } from '../ael/keys';
import { fieldLabel, sentenceCase } from '../ael/labels';
import type { ShowEntityDetail } from '../ael/schema';
import { carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { useCoarse } from '../theme/media';
import { KindIcon } from './KindIcon';
import { KindName } from './KindName';
import { kindLabel, layerDecoration, layerLabel } from './layer';
import { Breakable } from './Path';
import { PAIR, PAIR_LABEL, PAIRS } from './pair';
import { peekFacts } from './peek';
import { useRefHandler } from './refContext';
import { useScope } from './scope';

const PEEK_DELAY_MS = 250;

interface RefProps {
  entityKey: EntityKey | string;
  /** Show the hover/focus preview card (never on a touch screen). Default true. */
  peek?: boolean;
  /** `forbid`: a target across a forbidden boundary, its icon and underline in the forbid red. */
  tone?: 'forbid';
  /** Fit the enclosing box: a title too long for it truncates (the full title stays its name). */
  fit?: boolean;
}

/**
 * A reference to an entity, resolved against the enclosing WorkspaceScope. Its link is the
 * entity's page; where a `RefHandler` claims the click (the document selects it), a
 * plain click does that instead. Keys the graph does not know render as the raw key, dashed, with
 * no link. Every reference carries `data-ref`.
 */
export function Ref({ entityKey, peek = true, tone, fit = false }: RefProps) {
  const { graph } = useScope();
  const handler = useRefHandler();
  // A touch has no hover: the peek would open on the tap's focus and sit over what it selected.
  const coarse = useCoarse();
  const key = typeof entityKey === 'string' ? entityKey : keyOf(entityKey);
  const detail = graph.get(key);
  if (detail === undefined) {
    return (
      <span className="t-mono underline decoration-tertiary decoration-dashed decoration-1 underline-offset-[3px]">
        {key}
      </span>
    );
  }
  const trigger = <RefLink detail={detail} tone={tone} fit={fit} />;
  if (!peek || coarse || handler.peek === false) {
    return trigger;
  }
  return (
    <PreviewCard.Root>
      <PreviewCard.Trigger delay={PEEK_DELAY_MS} render={trigger} />
      <PreviewCard.Portal>
        <PreviewCard.Positioner
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={8}
          className="z-50"
        >
          <PreviewCard.Popup data-peek={key} className="surface-popup motion-popup w-[320px] p-3">
            <Peek detail={detail} />
          </PreviewCard.Popup>
        </PreviewCard.Positioner>
      </PreviewCard.Portal>
    </PreviewCard.Root>
  );
}

/** Receives the PreviewCard trigger's props (ref, hover/focus handlers) and spreads them. */
function RefLink({
  detail,
  tone,
  fit,
  ...triggerProps
}: ComponentPropsWithRef<'a'> & {
  detail: ShowEntityDetail;
  tone?: 'forbid';
  fit: boolean;
}) {
  const { ws, links } = useScope();
  const handler = useRefHandler();
  const { key: entity } = detail.entity;
  const key = keyOf(entity);
  const title = titleOf(detail.entity);
  const label = (
    <>
      <KindIcon kind={entity.kind} className={tone === 'forbid' ? 'text-forbid' : undefined} />
      <span
        className={clsx(
          title.mono ? 't-mono' : 't-strong',
          // The reference stands on its name's baseline, not on its icon's foot.
          'self-baseline underline decoration-[1.5px] underline-offset-[3px]',
          tone === 'forbid' ? 'decoration-forbid' : layerDecoration(entity.kind),
          fit && 'min-w-0 truncate',
        )}
      >
        {fit ? title.text : <Breakable text={title.text} />}
      </span>
    </>
  );
  const className = clsx(
    'inline-flex items-center gap-[5px] text-ink align-bottom',
    fit && 'min-w-0 max-w-full',
  );
  const hint = `${kindLabel(entity.kind)} (${layerLabel(layerOf(entity.kind))}) — ${title.text}`;
  if (links === 'inert') {
    return (
      <a
        {...triggerProps}
        role="link"
        tabIndex={0}
        aria-disabled="true"
        title={hint}
        data-ref={key}
        className={className}
      >
        {label}
      </a>
    );
  }
  const onClick = (event: MouseEvent<HTMLAnchorElement>) => {
    triggerProps.onClick?.(event);
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
      return;
    }
    if (handler.open !== undefined) {
      event.preventDefault();
      handler.open(key);
    }
  };
  return (
    <Link
      {...triggerProps}
      to="/w/$ws/e/$key"
      params={{ ws, key }}
      search={(prev: unknown) => carried(shellSearch.parse(prev))}
      onClick={onClick}
      title={hint}
      data-ref={key}
      className={className}
    >
      {label}
    </Link>
  );
}

function Peek({ detail }: { detail: ShowEntityDetail }) {
  const { graph } = useScope();
  const { entity } = detail;
  const title = titleOf(entity);
  return (
    <div className={clsx(PAIRS, 'flex flex-col gap-1.5')}>
      <div className="flex items-start gap-2">
        <span className="mt-[21px]">
          <KindIcon kind={entity.key.kind} size={18} />
        </span>
        <div className="flex min-w-0 flex-1 flex-col">
          <KindName entity={entity} />
          <span className={title.mono ? 't-mono' : 't-strong'}>{title.text}</span>
          <span className="t-mono-s text-tertiary">{keyOf(entity.key)}</span>
        </div>
      </div>
      <p className="t-body line-clamp-3">{entity.statement}</p>
      {peekFacts(detail, graph).map((fact) => (
        <div key={fact.field} className={PAIR}>
          <span className={clsx('t-label', PAIR_LABEL)}>
            {sentenceCase(fieldLabel(fact.field))}
          </span>
          <span className={fact.mono ? 't-mono' : 't-body'}>{fact.value}</span>
        </div>
      ))}
    </div>
  );
}
