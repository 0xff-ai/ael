// The Explorer, beside the sidemap from 1024, always there, its edge dragging its width: how
// entities are grouped (facet, component, file), then every entity as a tree in that order. In
// component order a component is its own row, its chevron showing what it hosts. File order is
// the workspace's files instead (`FileExplorer`), each opening its page. In one column the
// Explorer is a drawer.
//
// A row is an index entry into where the reader is looking: on the System Map it selects the
// entity, anywhere else the document scrolls to its passage.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { CaretRightIcon, PushPinSimpleIcon, XIcon } from '@phosphor-icons/react';
import { Link } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { lazy, Suspense, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { match } from 'ts-pattern';
import type { Graph } from '../ael/graph';
import type { MarkData } from '../ael/marks';
import { DIFF_LETTER, marksOn } from '../ael/marks';
import type { Place } from '../ael/search';
import { atPlace, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { Glide, HazardSwatch, KindIcon, useScope } from '../atoms';
import type { Order } from '../reading/order';
import { ORDER_LABEL, ORDER_SHORT, ORDERS, orderDocument } from '../reading/order';
import { TONE } from '../reading/tone';
import type { ExplorerEntity, ExplorerNode } from './explorerTree';
import { explorerTree, openFor } from './explorerTree';
import type { MarksControl } from './MarksSwitch';
import { MarksSwitch } from './MarksSwitch';

// The file tree's library loads only when the reader groups by file.
const FileExplorer = lazy(() =>
  import('./FileExplorer').then((m) => ({ default: m.FileExplorer })),
);

export type Subject =
  | { kind: 'system'; view: string }
  | { kind: 'entity'; key: string }
  | { kind: 'file'; path: string }
  | { kind: 'change' }
  | { kind: 'check' };

// ---------------------------------------------------------------- the Explorer panel

interface ExplorerProps {
  graph: Graph;
  order: Order;
  /** The entity the reader is at: the page's, the document's passage, the map's selection. */
  current?: string;
  /** The reader scrolled to `current`: the tree marks it and folds or unfolds nothing. */
  scrolled: boolean;
  /** The file the reader is on, when on one: the File grouping selects it. */
  currentFile?: string;
  place: Place;
  marks: MarkData;
  onOrder: (order: Order) => void;
  /** A row was followed; the drawer closes on it. */
  onFollow?: () => void;
  /** The marks switch, where the top bar is compact and leaves it out. */
  marksSwitch?: MarksControl;
  /** In the drawer: close it. */
  onClose?: () => void;
}

export function Explorer(props: ExplorerProps) {
  const { graph, order, current, marks, onClose } = props;
  const { ws } = useScope();
  const nodes = useMemo(
    () => (order === 'file' ? [] : explorerTree(orderDocument(graph, order))),
    [graph, order],
  );
  return (
    <div id="explorer" className="flex h-full min-w-0 flex-col">
      <div className="flex h-10 shrink-0 items-center justify-between pr-1 pl-3">
        <h2 className="t-section text-secondary">Explorer</h2>
        {onClose !== undefined && (
          <button
            type="button"
            aria-label="Close explorer"
            onClick={onClose}
            className="flex size-10 items-center justify-center text-secondary focus-inset hover:text-ink"
          >
            <XIcon size={18} aria-hidden />
          </button>
        )}
      </div>
      <div className="flex shrink-0 flex-col gap-2 px-3 pb-2">
        <ToggleGroup
          aria-label="Group by"
          value={[order]}
          onValueChange={(value) => {
            const next = ORDERS.find((o) => o === value[0]);
            if (next !== undefined) {
              props.onOrder(next);
            }
          }}
          className="flex gap-px border border-resting p-px"
        >
          {ORDERS.map((groupOrder) => (
            <Toggle
              key={groupOrder}
              value={groupOrder}
              title={`Group by ${ORDER_SHORT[groupOrder].toLowerCase()}`}
              aria-label={ORDER_LABEL[groupOrder]}
              className="t-label flex h-[22px] min-w-0 flex-auto items-center justify-center px-1.5 text-secondary focus-inset hover:text-ink data-pressed:bg-invert data-pressed:text-on-invert pointer-coarse:h-9"
            >
              {ORDER_SHORT[groupOrder]}
            </Toggle>
          ))}
        </ToggleGroup>
        {props.marksSwitch !== undefined && <MarksSwitch marks={props.marksSwitch} stacked />}
      </div>
      {order === 'file' ? (
        <Suspense fallback={<div className="min-h-0 flex-1 border-resting border-t" />}>
          <FileExplorer
            ws={ws}
            graph={graph}
            current={props.currentFile}
            marks={marks}
            onFollow={props.onFollow}
          />
        </Suspense>
      ) : (
        <Tree
          nodes={nodes}
          current={current}
          scrolled={props.scrolled}
          marks={marks}
          place={props.place}
          onFollow={props.onFollow}
          // Reset what the reader opened and closed when the grouping changes.
          key={order}
        />
      )}
    </div>
  );
}

// ---------------------------------------------------------------- the tree

/** Each level steps in by this much; every row keeps a twisty slot for its chevron. */
const STEP = 12;
const BASE = 6;
const TWISTY = 18;
const indent = (depth: number) => BASE + depth * STEP;

interface TreeProps {
  nodes: readonly ExplorerNode[];
  current?: string;
  scrolled: boolean;
  marks: MarkData;
  place: Place;
  onFollow?: () => void;
}

/**
 * Rows fold and unfold where the reader acts: on a chevron, or by going to an entity by name, which
 * unfolds what holds it. Scrolling only moves the mark, to the innermost row on show that holds the
 * place, so the tree stays still beside the text.
 */
function Tree({ nodes, current, scrolled, marks, place, onFollow }: TreeProps) {
  const scroller = useRef<HTMLElement>(null);
  const path = useMemo(
    () => (current === undefined ? [] : openFor(nodes, current)),
    [nodes, current],
  );
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set(path));
  const [seen, setSeen] = useState(current);
  if (seen !== current) {
    setSeen(current);
    // The document's first place comes from its scroll too: the tree opens there.
    if (!scrolled || seen === undefined) {
      setOpened(opened.union(new Set(path)));
    }
  }
  const open = (id: string) => opened.has(id);
  const toggle = (id: string) =>
    setOpened((ids) => (ids.has(id) ? ids.difference(new Set([id])) : ids.union(new Set([id]))));
  const holder = path.find((id) => !opened.has(id));
  useLayoutEffect(() => {
    const row =
      scroller.current?.querySelector(`[data-nav-key="${CSS.escape(current ?? '')}"]`) ??
      scroller.current?.querySelector(`[data-nav-id="${CSS.escape(holder ?? '')}"]`);
    row?.scrollIntoView({ block: 'nearest' });
  }, [current, holder]);
  const ctx: RowsContext = { current, holder, marks, place, onFollow, open, toggle };
  return (
    <nav
      ref={scroller}
      aria-label="Entities"
      className="min-h-0 flex-1 overflow-y-auto border-resting border-t pt-1.5 pb-6"
    >
      <Glide fill="bg-selection">
        <Rows nodes={nodes} depth={0} ctx={ctx} />
      </Glide>
    </nav>
  );
}

interface RowsContext {
  current?: string;
  /** The folded row that holds `current`, when its own is not on show. */
  holder?: string;
  marks: MarkData;
  place: Place;
  onFollow?: () => void;
  open: (id: string) => boolean;
  toggle: (id: string) => void;
}

const APART = 'mt-2 border-resting border-t pt-2';

function Rows({
  nodes,
  depth,
  ctx,
}: {
  nodes: readonly ExplorerNode[];
  depth: number;
  ctx: RowsContext;
}) {
  return (
    <>
      {nodes.map((node, i) => {
        // At the top, component order's components stand apart from the facets before and after them.
        const before = nodes[i - 1];
        const apart = depth === 0 && before !== undefined && before.type !== node.type && APART;
        if (node.type === 'group' && node.nested) {
          return (
            // biome-ignore lint/a11y/useSemanticElements: a labelled run of tree rows, not a fieldset
            <div key={node.id} role="group" aria-label={node.title}>
              <div
                className="flex h-6 items-end pr-3 pb-0.5"
                style={{ paddingLeft: indent(depth) + TWISTY }}
              >
                <span className="t-section min-w-0 truncate text-tertiary">{node.title}</span>
              </div>
              <Rows nodes={node.children} depth={depth} ctx={ctx} />
            </div>
          );
        }
        if (node.type === 'group') {
          const isOpen = ctx.open(node.id);
          return (
            <div key={node.id} className={clsx(apart)}>
              <button
                type="button"
                data-glide-item
                data-nav-id={node.id}
                aria-expanded={isOpen}
                aria-current={node.id === ctx.holder ? 'true' : undefined}
                onClick={() => ctx.toggle(node.id)}
                title={node.path ? node.title : undefined}
                className={clsx(
                  'flex h-6 w-full items-center pr-3 text-left focus-inset pointer-coarse:h-10',
                  node.id === ctx.holder && 'bg-selection',
                )}
                style={{ paddingLeft: indent(depth) }}
              >
                <Twisty open={isOpen} />
                {node.layer !== undefined && (
                  <span
                    aria-hidden
                    className={clsx('mr-1.5 size-[7px] shrink-0', TONE[node.layer].bg)}
                  />
                )}
                <span
                  className={clsx(
                    'min-w-0 flex-1 truncate',
                    node.path ? 't-mono-s text-ink' : 't-strong',
                  )}
                >
                  {node.title}
                </span>
              </button>
              {isOpen && (
                <Nest depth={depth}>
                  <Rows nodes={node.children} depth={depth + 1} ctx={ctx} />
                </Nest>
              )}
            </div>
          );
        }
        return (
          <div key={node.id} className={clsx(apart)}>
            <EntityRows node={node} depth={depth} ctx={ctx} />
          </div>
        );
      })}
    </>
  );
}

/** A folded level's rows, with a hairline guide under its parent's chevron. */
function Nest({ depth, children }: { depth: number; children: ReactNode }) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: a tree level, not a fieldset
    <div role="group" className="relative">
      <span
        aria-hidden
        className="absolute top-0 bottom-1 w-px bg-resting"
        style={{ left: indent(depth) + TWISTY / 2 - 0.5 }}
      />
      {children}
    </div>
  );
}

function Twisty({ open, inverted = false }: { open: boolean; inverted?: boolean }) {
  return (
    <span
      aria-hidden
      className={clsx(
        'flex shrink-0 items-center justify-center',
        inverted ? 'text-on-invert' : 'text-secondary',
      )}
      style={{ width: TWISTY }}
    >
      <CaretRightIcon
        size={11}
        weight="bold"
        className={clsx('transition-transform duration-100', open && 'rotate-90')}
      />
    </span>
  );
}

/**
 * Type class of an entity row's title: mono when the title is mono, strong for a folding or
 * top-level row, body otherwise.
 */
function titleTypeClass(mono: boolean, folds: boolean, depth: number): string {
  return match({ mono, strong: folds || depth === 0 })
    .with({ mono: true }, () => 't-mono')
    .with({ strong: true }, () => 't-strong')
    .otherwise(() => 't-body');
}

/** `page` for the entity's own row, `true` for a folded one that holds it. */
function currentOf(isCurrent: boolean, isHolder: boolean): 'page' | 'true' | undefined {
  if (isCurrent) {
    return 'page';
  }
  return isHolder ? 'true' : undefined;
}

function EntityRows({
  node,
  depth,
  ctx,
}: {
  node: ExplorerEntity;
  depth: number;
  ctx: RowsContext;
}) {
  const { ws } = useScope();
  const { key, detail } = node;
  const isCurrent = key === ctx.current;
  const isHolder = !isCurrent && node.id === ctx.holder;
  const title = titleOf(detail.entity);
  const words = marksOn(ctx.marks, key);
  const folds = node.children.length > 0;
  const isOpen = folds && ctx.open(node.id);
  const titleType = titleTypeClass(title.mono, folds, depth);
  return (
    <>
      <div data-glide-item className="relative">
        <Link
          to="/w/$ws"
          params={{ ws }}
          search={(prev) => atPlace(shellSearch.parse(prev), ctx.place, key)}
          resetScroll={false}
          onClick={() => ctx.onFollow?.()}
          data-nav-key={key}
          data-nav-id={node.id}
          aria-current={currentOf(isCurrent, isHolder)}
          title={words.length > 0 ? words.join(', ') : undefined}
          style={{ paddingLeft: indent(depth) + TWISTY }}
          className={clsx(
            'flex h-6 items-center gap-1.5 whitespace-nowrap pr-3 focus-inset pointer-coarse:h-10',
            isCurrent ? 'bg-invert text-on-invert' : 'text-ink',
            isHolder && 'bg-selection',
          )}
        >
          <KindIcon
            kind={detail.entity.key.kind}
            className={isCurrent ? 'text-on-invert' : undefined}
          />
          <span className={clsx('min-w-0 flex-1 truncate', titleType)}>{title.text}</span>
          <Glyphs marks={ctx.marks} entityKey={key} current={isCurrent} />
        </Link>
        {folds && (
          <button
            type="button"
            aria-label={`${isOpen ? 'Collapse' : 'Expand'} ${title.text}`}
            aria-expanded={isOpen}
            onClick={() => ctx.toggle(node.id)}
            className="absolute top-0 flex h-6 items-center justify-center focus-inset hover:bg-selection pointer-coarse:h-10"
            style={{ left: indent(depth), width: TWISTY }}
          >
            <Twisty open={isOpen} inverted={isCurrent} />
          </button>
        )}
      </div>
      {isOpen && (
        <Nest depth={depth}>
          <Rows nodes={node.children} depth={depth + 1} ctx={ctx} />
        </Nest>
      )}
    </>
  );
}

function Glyphs({
  marks,
  entityKey,
  current,
}: {
  marks: MarkData;
  entityKey: string;
  current: boolean;
}) {
  const findings = marks.health?.get(entityKey);
  const change = marks.diff?.get(entityKey);
  const pinned = marks.pinned?.has(entityKey) ?? false;
  if (findings === undefined && change === undefined && !pinned) {
    return null;
  }
  return (
    <span className={clsx('flex shrink-0 items-center gap-1', current && 'text-on-invert')}>
      {findings !== undefined && <HazardSwatch />}
      {change !== undefined && <span className="t-mono-s">{DIFF_LETTER[change]}</span>}
      {pinned && <PushPinSimpleIcon size={12} aria-hidden />}
    </span>
  );
}
