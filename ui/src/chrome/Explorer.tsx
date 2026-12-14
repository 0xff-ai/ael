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
import { CaretRightIcon, LockSimpleIcon, XIcon } from '@phosphor-icons/react';
import { Link } from '@tanstack/react-router';
import { lazy, type ReactNode, Suspense, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Graph } from '../ael/graph';
import { DIFF_LETTER, type MarkData, marksOn } from '../ael/marks';
import { atDocument, atMap, atSpec, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { Glide, HazardSwatch, KindIcon, useScope } from '../atoms';
import { PackMarks } from '../packs/ui/PackMarks';
import { ORDER_LABEL, ORDER_SHORT, ORDERS, type Order, orderDocument } from '../reading/order';
import { TONE } from '../reading/tone';
import { type ExplorerEntity, type ExplorerNode, explorerTree, openFor } from './explorerTree';
import { type MarksControl, MarksSwitch } from './MarksSwitch';

// The file tree's library loads only when the reader groups by file.
const FileExplorer = lazy(() =>
  import('./FileExplorer').then((m) => ({ default: m.FileExplorer })),
);

export type Subject =
  | { kind: 'system'; view: string }
  | { kind: 'entity'; key: string }
  | { kind: 'file'; path: string }
  | { kind: 'pack'; pack: string }
  | { kind: 'change' }
  | { kind: 'check' };

/** Where a row takes the reader: the System Map's selection, the `.ael` source, or the document's passage. */
export type Place = 'map' | 'document' | 'spec';

// ---------------------------------------------------------------- the Explorer panel

interface ExplorerProps {
  graph: Graph;
  order: Order;
  /** The entity the reader is at: the page's, the document's passage, the map's selection. */
  current?: string;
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
        <h2 className="t-caps text-secondary">Explorer</h2>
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
            if (next !== undefined) props.onOrder(next);
          }}
          className="flex gap-px border border-resting p-px"
        >
          {ORDERS.map((o) => (
            <Toggle
              key={o}
              value={o}
              title={`Group by ${ORDER_SHORT[o].toLowerCase()}`}
              aria-label={ORDER_LABEL[o]}
              className="t-label flex h-[22px] min-w-0 flex-auto items-center justify-center px-1.5 text-secondary focus-inset hover:text-ink data-pressed:bg-invert data-pressed:text-on-invert pointer-coarse:h-9"
            >
              {ORDER_SHORT[o]}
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
  marks: MarkData;
  place: Place;
  onFollow?: () => void;
}

function Tree({ nodes, current, marks, place, onFollow }: TreeProps) {
  const scroller = useRef<HTMLElement>(null);
  const path = useMemo(
    () => new Set(current === undefined ? [] : openFor(nodes, current)),
    [nodes, current],
  );
  const [toggled, setToggled] = useState<Record<string, boolean>>({});
  // A new current entity opens its path again, whatever the reader closed on the way.
  const [seen, setSeen] = useState(current);
  if (seen !== current) {
    setSeen(current);
    setToggled((t) => Object.fromEntries(Object.entries(t).filter(([id]) => !path.has(id))));
  }
  const open = (id: string) => toggled[id] ?? path.has(id);
  const toggle = (id: string) => setToggled((t) => ({ ...t, [id]: !open(id) }));
  useLayoutEffect(() => {
    const selector = `[data-nav-key="${CSS.escape(current ?? '')}"]`;
    scroller.current?.querySelector(selector)?.scrollIntoView({ block: 'nearest' });
  }, [current]);
  const ctx: RowsContext = { current, marks, place, onFollow, open, toggle };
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
  marks: MarkData;
  place: Place;
  onFollow?: () => void;
  open: (id: string) => boolean;
  toggle: (id: string) => void;
}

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
      {nodes.map((n, i) => {
        // Top-level groups after components (component order's unhosted entities) stand apart.
        const apart = depth === 0 && n.type === 'group' && nodes[i - 1]?.type === 'entity';
        if (n.type === 'group' && n.nested) {
          return (
            // biome-ignore lint/a11y/useSemanticElements: a labelled run of tree rows, not a fieldset
            <div key={n.id} role="group" aria-label={n.title}>
              <div
                className="flex h-6 items-end pr-3 pb-0.5"
                style={{ paddingLeft: indent(depth) + TWISTY }}
              >
                <span className="t-caps min-w-0 truncate text-tertiary">{n.title}</span>
              </div>
              <Rows nodes={n.children} depth={depth} ctx={ctx} />
            </div>
          );
        }
        if (n.type === 'group') {
          const isOpen = ctx.open(n.id);
          return (
            <div key={n.id} className={apart ? 'mt-2 border-resting border-t pt-2' : ''}>
              <button
                type="button"
                data-glide-item
                aria-expanded={isOpen}
                onClick={() => ctx.toggle(n.id)}
                title={n.path ? n.title : undefined}
                className="flex h-6 w-full items-center pr-3 text-left focus-inset pointer-coarse:h-10"
                style={{ paddingLeft: indent(depth) }}
              >
                <Twisty open={isOpen} />
                {n.layer !== undefined && (
                  <span aria-hidden className={`mr-1.5 size-[7px] shrink-0 ${TONE[n.layer].bg}`} />
                )}
                <span
                  className={`min-w-0 flex-1 truncate ${n.path ? 't-mono-s text-ink' : 't-strong'}`}
                >
                  {n.title}
                </span>
              </button>
              {isOpen && (
                <Nest depth={depth}>
                  <Rows nodes={n.children} depth={depth + 1} ctx={ctx} />
                </Nest>
              )}
            </div>
          );
        }
        return <EntityRows key={n.id} node={n} depth={depth} ctx={ctx} />;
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
      className={`flex shrink-0 items-center justify-center ${inverted ? 'text-on-invert' : 'text-secondary'}`}
      style={{ width: TWISTY }}
    >
      <CaretRightIcon
        size={11}
        weight="bold"
        className={`transition-transform duration-100 ${open ? 'rotate-90' : ''}`}
      />
    </span>
  );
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
  const title = titleOf(detail.entity);
  const words = marksOn(ctx.marks, key);
  const folds = node.children.length > 0;
  const isOpen = folds && ctx.open(node.id);
  return (
    <>
      <div data-glide-item className="relative">
        <Link
          to="/w/$ws"
          params={{ ws }}
          search={(prev) => {
            const parsed = shellSearch.parse(prev);
            if (ctx.place === 'map') return atMap(parsed, key);
            if (ctx.place === 'spec') return atSpec(parsed, key);
            return atDocument(parsed, key);
          }}
          resetScroll={false}
          onClick={() => ctx.onFollow?.()}
          data-nav-key={key}
          aria-current={isCurrent ? 'page' : undefined}
          title={words.length > 0 ? words.join(',') : undefined}
          style={{ paddingLeft: indent(depth) + TWISTY }}
          className={`flex h-6 items-center gap-1.5 whitespace-nowrap pr-3 focus-inset pointer-coarse:h-10 ${isCurrent ? 'bg-invert text-on-invert' : 'text-ink'}`}
        >
          <KindIcon
            kind={detail.entity.key.kind}
            className={isCurrent ? 'text-on-invert' : undefined}
          />
          <span
            className={`min-w-0 flex-1 truncate ${title.mono ? 't-mono' : folds || depth === 0 ? 't-strong' : 't-body'}`}
          >
            {title.text}
          </span>
          <PackMarks entity={key} current={isCurrent} />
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
  const locked = marks.locked?.has(entityKey) ?? false;
  if (findings === undefined && change === undefined && !locked) return null;
  return (
    <span className={`flex shrink-0 items-center gap-1 ${current ? 'text-on-invert' : ''}`}>
      {findings !== undefined && <HazardSwatch />}
      {change !== undefined && <span className="t-mono-s">{DIFF_LETTER[change]}</span>}
      {locked && <LockSimpleIcon size={12} aria-hidden />}
    </span>
  );
}
