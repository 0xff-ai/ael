// An entity in brief, over the System Map where the docked pane is closed, and what the map can do
// with it, which the docked pane offers too.
import { XIcon } from '@phosphor-icons/react';
import { Link, useNavigate, useSearch } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { regimesOf } from '../ael/body';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { atDocument, atMap, carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { atPerspective, useWorkbenchPerspectives } from '../app/perspective';
import { partsText } from '../atlas/geometry';
import type { AtlasNode, Projection } from '../atlas/projection';
import { nodesByKey } from '../atlas/projection';
import { HoldsIn, KindIcon, KindName, Ref, RefHandlerProvider } from '../atoms';
import { ACTION } from './controls';

interface EntityActionsProps {
  ws: string;
  entity: string;
  /** What the map draws the entity as; undefined where it draws no box for it. */
  node: AtlasNode | undefined;
  onToggle: (container: string, open: boolean) => void;
  onDrill: (component: string) => void;
}

export function EntitySummaryCard({
  ws,
  graph,
  entity,
  projection,
  onClose,
  onToggle,
  onDrill,
}: Omit<EntityActionsProps, 'node'> & {
  graph: Graph;
  projection: Projection;
  /** Absent: the card previews what is pointed at, and there is no selection to clear. */
  onClose?: () => void;
}) {
  const navigate = useNavigate();
  const detail = graph.get(entity);
  if (detail === undefined) {
    return null;
  }
  const node = nodesByKey(projection.nodes).get(entity);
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
  return (
    <RefHandlerProvider
      value={{
        // A reference in the card moves the map's selection; its page stays a cmd-click away.
        open: (key) =>
          void navigate({
            to: '/w/$ws',
            params: { ws },
            search: (prev: unknown) => atMap(shellSearch.parse(prev), key),
            resetScroll: false,
          }),
        peek: false,
      }}
    >
      <section
        aria-label={`${title.text} on the map`}
        data-map-card={entity}
        className="flex flex-col gap-2.5"
      >
        <header className="flex items-start gap-2">
          <span className="mt-[21px]">
            <KindIcon kind={detail.entity.key.kind} size={18} />
          </span>
          <div className="flex min-w-0 flex-1 flex-col">
            <KindName entity={detail.entity} />
            <h2 className={clsx(title.mono ? 't-mono' : 't-strong', 'break-words')}>
              {title.text}
            </h2>
            <span className="t-mono-s break-all text-tertiary">{entity}</span>
          </div>
          {onClose !== undefined && (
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
          <p className="t-body line-clamp-4 text-pretty">{detail.entity.statement}</p>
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
        <EntityActions ws={ws} entity={entity} node={node} onToggle={onToggle} onDrill={onDrill}>
          <Link
            to="/w/$ws/e/$key"
            params={{ ws, key: entity }}
            search={(prev: unknown) => carried(shellSearch.parse(prev))}
            className={ENTITY_ACTION}
          >
            Open page
          </Link>
        </EntityActions>
      </section>
    </RefHandlerProvider>
  );
}

const ENTITY_ACTION = clsx(
  ACTION,
  'inline-flex items-center pointer-coarse:h-9 pointer-coarse:px-2.5',
);

/** Where the map leads from an entity: the document, its interior, another perspective. */
export function EntityActions({
  ws,
  entity,
  node,
  onToggle,
  onDrill,
  children,
}: EntityActionsProps & { children?: ReactNode }) {
  const activeView = useSearch({ strict: false, select: (s) => (s as { view?: string }).view });
  const extraPerspectives = useWorkbenchPerspectives();
  return (
    <div className="flex flex-wrap gap-1.5">
      <Link
        to="/w/$ws"
        params={{ ws }}
        search={(prev: unknown) => atDocument(shellSearch.parse(prev), entity)}
        className={ENTITY_ACTION}
      >
        Read in document
      </Link>
      {children}
      {node !== undefined && (node.parts !== undefined || node.open === true) && (
        <button
          type="button"
          onClick={() => onToggle(entity, node.open !== true)}
          className={ENTITY_ACTION}
        >
          {node.open === true ? 'Collapse' : 'Expand'}
        </button>
      )}
      {node?.interior === true && (
        <button type="button" onClick={() => onDrill(entity)} className={ENTITY_ACTION}>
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
            search={(prev: unknown) => atPerspective(shellSearch.parse(prev), perspective, entity)}
            className={ENTITY_ACTION}
          >
            {perspective.entityActionLabel}
          </Link>
        ))}
    </div>
  );
}
