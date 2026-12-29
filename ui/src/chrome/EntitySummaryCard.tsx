// Shared entity summary card rendered both floating/sheeted on the System Map (`data-map-card`)
// and inside the docked `.ael | Summary` right-hand pane (`SpecPane`).
import { XIcon } from '@phosphor-icons/react';
import { Link, useNavigate, useSearch } from '@tanstack/react-router';
import { clsx } from 'clsx';
import { useMemo } from 'react';
import { regimesOf } from '../ael/body';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { atDocument, atMap, carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { atPerspective, useWorkbenchPerspectives } from '../app/perspective';
import { partsText } from '../atlas/geometry';
import type { AtlasNode, Projection } from '../atlas/projection';
import { HoldsIn, KindIcon, kindLabel, layerText, Ref, RefHandlerProvider } from '../atoms';

function findNode(nodes: readonly AtlasNode[], key: string): AtlasNode | undefined {
  for (const atlasNode of nodes) {
    if (atlasNode.key === key) {
      return atlasNode;
    }
    const inner = findNode(atlasNode.members, key);
    if (inner !== undefined) {
      return inner;
    }
  }
  return undefined;
}

export interface EntitySummaryCardProps {
  ws: string;
  graph: Graph;
  entity: string;
  projection?: Projection;
  /** Floating/sheeted directly over the System Map canvas (`data-map-card`). */
  mapCard?: boolean;
  pinned?: boolean;
  onKeep?: () => void;
  onClose?: () => void;
  onShowSpec?: () => void;
  onToggle?: (container: string, open: boolean) => void;
  onDrill?: (component: string) => void;
}

export function EntitySummaryCard({
  ws,
  graph,
  entity,
  projection,
  mapCard = false,
  pinned = false,
  onKeep,
  onClose,
  onShowSpec,
  onToggle,
  onDrill,
}: EntitySummaryCardProps) {
  const navigate = useNavigate();
  const activeView = useSearch({ strict: false, select: (s) => (s as { view?: string }).view });
  const extraPerspectives = useWorkbenchPerspectives();
  const detail = graph.get(entity);
  const node = useMemo(
    () => (projection === undefined ? undefined : findNode(projection.nodes, entity)),
    [projection, entity],
  );
  if (detail === undefined) {
    return null;
  }
  const title = titleOf(detail.entity);
  const related = (rel: string, incoming = false) =>
    (incoming ? graph.incoming(entity, rel) : graph.outgoing(entity, rel)).map((edge) =>
      keyOf(incoming ? edge.src : edge.dst),
    );
  const groups: { label: string; keys: string[]; tone?: 'forbid' }[] = [
    { label: 'Uses', keys: related('uses') },
    { label: 'Forbids', keys: related('forbids'), tone: 'forbid' as const },
    { label: 'Used by', keys: related('uses', true) },
  ].filter((group) => group.keys.length > 0);
  const action = mapCard
    ? 't-label inline-flex items-center border border-resting px-1.5 py-px text-ink hover:bg-selection focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:h-9 pointer-coarse:px-2.5'
    : 't-label inline-flex items-center border border-resting px-2 py-0.5 text-ink hover:bg-selection transition-transform duration-100 ease-out active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:h-9 pointer-coarse:px-2.5';
  return (
    <RefHandlerProvider
      value={{
        // A reference in the card moves the map's selection; its page stays a cmd-click away.
        open: (key) => {
          void navigate({
            to: '/w/$ws',
            params: { ws },
            search: (prev: unknown) => atMap(shellSearch.parse(prev), key),
            resetScroll: false,
          });
          return true;
        },
        peek: false,
      }}
    >
      <section
        aria-label={mapCard ? `${title.text} on the map` : `${title.text} summary`}
        data-map-card={mapCard ? entity : undefined}
        onPointerEnter={mapCard && !pinned ? onKeep : undefined}
        className={clsx('flex flex-col', mapCard ? 'gap-2.5' : 'gap-3')}
      >
        <header className="flex items-start gap-2">
          <KindIcon kind={detail.entity.key.kind} size={18} className="mt-[14px] shrink-0" />
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className={clsx('t-note leading-none', layerText(detail.entity.key.kind))}>
              {kindLabel(detail.entity.key.kind)}
            </span>
            <h2 className={clsx(title.mono ? 't-mono' : 't-strong', 'break-words')}>
              {title.text}
            </h2>
            <span className="t-mono-s break-all text-tertiary">{entity}</span>
          </div>
          {pinned && onClose !== undefined && (
            <button
              type="button"
              aria-label="Clear selection"
              title="Clear selection"
              onClick={onClose}
              className="touch-hit flex size-6 shrink-0 items-center justify-center text-secondary transition-transform duration-100 ease-out hover:text-ink active:scale-[0.97]"
            >
              <XIcon size={14} aria-hidden />
            </button>
          )}
        </header>
        {detail.entity.statement !== '' && (
          <p className={clsx('t-body text-pretty', mapCard && 'line-clamp-4')}>
            {detail.entity.statement}
          </p>
        )}
        <HoldsIn regimes={regimesOf(detail.entity.body)} />
        {node?.parts !== undefined && <p className="t-label">{partsText(node.parts)}</p>}
        {groups.map((group) => (
          <div key={group.label} className="flex flex-col gap-1">
            <span className={clsx('t-label', group.tone === 'forbid' && 'text-forbid')}>
              {group.label}
            </span>
            <ul className="flex flex-wrap gap-x-3 gap-y-1.5">
              {group.keys.map((entityKey) => (
                <li key={entityKey} className="min-w-0">
                  <Ref entityKey={entityKey} tone={group.tone} />
                </li>
              ))}
            </ul>
          </div>
        ))}
        <div className={clsx('flex flex-wrap gap-1.5', mapCard ? 'pt-0.5' : 'pt-1')}>
          {onShowSpec !== undefined && (
            <button type="button" onClick={onShowSpec} className={action}>
              View in .ael
            </button>
          )}
          <Link
            to="/w/$ws"
            params={{ ws }}
            search={(prev: unknown) => atDocument(shellSearch.parse(prev), entity)}
            className={action}
          >
            Read in document
          </Link>
          <Link
            to="/w/$ws/e/$key"
            params={{ ws, key: entity }}
            search={(prev: unknown) => carried(shellSearch.parse(prev))}
            className={action}
          >
            Open page
          </Link>
          {onToggle !== undefined &&
            node !== undefined &&
            (node.parts !== undefined || node.open === true) && (
              <button
                type="button"
                onClick={() => onToggle(entity, node.open !== true)}
                className={action}
              >
                {node.open === true ? 'Collapse' : 'Expand'}
              </button>
            )}
          {onDrill !== undefined && node?.interior === true && (
            <button type="button" onClick={() => onDrill(entity)} className={action}>
              Inside
            </button>
          )}
          {extraPerspectives
            .filter(
              (perspective) =>
                perspective.entityActionLabel !== undefined && activeView !== perspective.id,
            )
            .map((perspective) => (
              <Link
                key={perspective.id}
                to="/w/$ws"
                params={{ ws }}
                search={(prev: unknown) =>
                  atPerspective(shellSearch.parse(prev), perspective, entity)
                }
                className={action}
              >
                {perspective.entityActionLabel}
              </Link>
            ))}
        </div>
      </section>
    </RefHandlerProvider>
  );
}
