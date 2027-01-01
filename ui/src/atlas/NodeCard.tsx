// What every node of the atlas shares (its link, its state, its handlers, its controls), and the card
// of a scoped level. The card is the map's link: a click selects its entity, cmd/ctrl-click opens the
// entity's page, and a double click drills into its interior.
import {
  ArrowsInSimpleIcon,
  ArrowsOutSimpleIcon,
  CaretRightIcon,
  KeyIcon,
  ProhibitIcon,
  PushPinSimpleIcon,
  ShieldCheckIcon,
  ShieldWarningIcon,
} from '@phosphor-icons/react';
import { Link, useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { KeyboardEvent, MouseEvent, PointerEvent, ReactNode } from 'react';
import { DIFF_LETTER } from '../ael/marks';
import { atMap, carried } from '../ael/moves';
import type { ShellSearch } from '../ael/search';
// Each atom from its own module, not the `../atoms` barrel: the barrel also loads `Ref` and
// `FileLink`, which load the search schemas (zod), and the front page draws this map without them.
import { HazardSwatch } from '../atoms/HazardSwatch';
import { KindIcon } from '../atoms/KindIcon';
import { layerText } from '../atoms/layer';
import { useScope } from '../atoms/scope';
import type { Box } from '../diagrams/geometry';
import type { CanvasProps } from './Canvas';
import type { PlacedNode } from './elk';
import type { ForbidRole, NodeMarks, SpotClass, TrustMark } from './focus';
import { markWords, spotClass } from './focus';
import type { Card } from './geometry';
import { factsOf } from './geometry';
import { cardBorder, cardFill, clickBox, dim, ICON_TONE, litState, place } from './nodeStyle';
import type { AtlasNode } from './projection';

/** The label word of a card that is forbidden, or that contains a forbidden component. */
const FORBID_WORD: Record<ForbidRole, string> = {
  forbidden: 'forbidden',
  partial: 'contains forbidden component',
};

/** The label word a spotlight class adds to a card; `out` adds none. */
const SPOT_WORD: Record<SpotClass, string | undefined> = {
  root: 'spotlight root',
  kept: 'kept',
  related: 'related',
  out: undefined,
};

export const TRUST_ICON: Record<TrustMark, ReactNode> = {
  privileged: <ShieldCheckIcon size={13} aria-hidden />,
  untrusted: <ShieldWarningIcon size={13} aria-hidden />,
  secret: <KeyIcon size={13} aria-hidden />,
};

/** What the map's overlays, marks and spotlight say about one node. */
export interface NodeState {
  spot: SpotClass | undefined;
  /** The spotlight reads this entity whatever its scope. */
  essential: boolean;
  marks: NodeMarks | undefined;
  trust: readonly TrustMark[];
  /** The flow steps that stand as this node. */
  steps: readonly number[] | undefined;
  selected: boolean;
  forbidRole: ForbidRole | undefined;
}

export const stateOf = (
  canvas: CanvasProps,
  key: string,
  forbidRole: ForbidRole | undefined,
): NodeState => ({
  spot: canvas.spotlight === undefined ? undefined : spotClass(canvas.spotlight, key),
  essential: canvas.spotlight?.essential.has(key) ?? false,
  marks: canvas.marks.get(key),
  trust: canvas.trust?.glyphs.get(key) ?? [],
  steps: canvas.steps ? canvas.highlight.steps.get(key) : undefined,
  selected: canvas.selected === key,
  forbidRole,
});

/** A card's accessible name: its title, its kind, and a word for every state it is drawn in. */
export function nodeLabel(node: AtlasNode, card: Card, state: NodeState): string {
  const { spot, essential, marks, trust, steps, forbidRole } = state;
  const title = card.tile?.title ?? card.lines.join(' ');
  return [
    card.owner === undefined ? title : `${card.owner} / ${title}`,
    node.entity.kind,
    node.stub ? 'outside' : undefined,
    ...factsOf(node).map(({ text }) => text),
    forbidRole === undefined ? undefined : FORBID_WORD[forbidRole],
    spot === undefined ? undefined : SPOT_WORD[spot],
    essential ? 'essential' : undefined,
    ...markWords(marks),
    ...trust,
    steps === undefined ? undefined : `step ${steps.join(', ')}`,
  ]
    .filter((word) => word !== undefined)
    .join(', ');
}

/** A card's kind icon and its title's lines, under its kind and owner. */
function NodeFace({
  node,
  card,
  spot,
}: {
  node: AtlasNode;
  card: Card;
  spot: SpotClass | undefined;
}) {
  const { kind } = node.entity;
  const inverse = spot === 'root' || spot === 'kept';
  const textTone = clsx(!inverse && 'text-secondary');
  const iconTone = spot === undefined ? undefined : ICON_TONE[spot];
  return (
    <>
      <KindIcon kind={kind} className={clsx('mt-0.5 shrink-0', iconTone)} />
      <span className="flex min-w-0 flex-1 flex-col">
        {(card.kind !== undefined || card.owner !== undefined) && (
          <span className="t-note row-map truncate">
            {card.kind !== undefined && (
              <span className={inverse ? textTone : layerText(kind)}>{card.kind}</span>
            )}
            {card.kind !== undefined && card.owner !== undefined && (
              <span className={textTone}> / </span>
            )}
            {card.owner !== undefined && <span className={textTone}>{card.owner}</span>}
          </span>
        )}
        {card.lines.map((line, i) => (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: a title's lines never reorder
            key={i}
            className={clsx('row-map truncate', card.mono ? 't-mono' : 't-strong')}
          >
            {line}
          </span>
        ))}
      </span>
    </>
  );
}

/** What a closed container holds, uses and forbids, in words. */
export function Facts({
  node,
  tone,
  plain,
  className,
}: {
  node: AtlasNode;
  tone: string;
  /** On a filled card, what it forbids keeps the card's ink. */
  plain: boolean;
  className?: string;
}) {
  return (
    <span className={clsx('t-note flex shrink-0 gap-2.5 whitespace-nowrap', tone, className)}>
      {factsOf(node).map(({ text, forbids }) => (
        <span key={text} className={forbids && !plain ? 'text-forbid' : undefined}>
          {text}
        </span>
      ))}
    </span>
  );
}

/** What hangs on a card's edges: essential to the spotlight, findings, flow steps, glyphs. */
function NodeTags({ state }: { state: NodeState }) {
  const { essential, marks, steps, trust, forbidRole } = state;
  return (
    <>
      {essential && (
        <span
          aria-hidden
          className="pointer-events-none absolute -inset-[5px] border-[1.5px] border-ink"
        />
      )}
      {forbidRole === 'forbidden' && (
        <span
          aria-hidden
          className="pointer-events-none absolute -top-2 -right-2 z-10 flex size-[18px] items-center justify-center border border-forbid bg-forbid-tint text-forbid"
        >
          <ProhibitIcon size={11} weight="bold" aria-hidden />
        </span>
      )}
      {marks !== undefined && marks.findings > 0 && (
        <span aria-hidden className="hazard pointer-events-none absolute inset-y-0 left-0 w-1" />
      )}
      {steps !== undefined && (
        <span
          aria-hidden
          className="t-note pointer-events-none absolute -top-2.5 -left-2 z-10 bg-invert px-1 font-medium text-on-invert"
        >
          {steps.join(', ')}
        </span>
      )}
      {forbidRole !== 'forbidden' && <Corner marks={marks} trust={trust} />}
    </>
  );
}

/** Opens or closes a container in place, and drills into an open one. */
export function NodeControls({
  node,
  title,
  onToggle,
  onDrill,
}: {
  node: AtlasNode;
  title: string;
  onToggle: CanvasProps['onToggle'];
  onDrill: CanvasProps['onDrill'];
}) {
  const open = node.open === true;
  const button = clsx(
    'touch-hit flex w-7 shrink-0 items-center justify-center',
    'hover:bg-selection',
    // On a card a rule parts the button from the name.
    !open && 'border-resting border-l',
    'focus-visible:outline-2 focus-visible:outline-accent',
  );
  const toggleLabel = `${open ? 'Collapse' : 'Expand'} ${title}`;
  return (
    <>
      {(node.parts !== undefined || open) && (
        <button
          type="button"
          aria-label={toggleLabel}
          title={toggleLabel}
          aria-expanded={open}
          onClick={() => onToggle(node.key, !open)}
          className={button}
        >
          {open ? (
            <ArrowsInSimpleIcon size={14} aria-hidden />
          ) : (
            <ArrowsOutSimpleIcon size={14} aria-hidden />
          )}
        </button>
      )}
      {open && node.interior && (
        <button
          type="button"
          aria-label={`Inside ${title}`}
          title={`Inside ${title}`}
          onClick={() => onDrill(node.key)}
          className={button}
        >
          <CaretRightIcon size={14} aria-hidden />
        </button>
      )}
    </>
  );
}

/** What a node answers to: the pointer over it, and the keyboard on its link. */
export interface NodeHandlers {
  hover: {
    onPointerEnter: (event: PointerEvent) => void;
    onPointerLeave: (event: PointerEvent) => void;
  };
  link: {
    onKeyDown: (event: KeyboardEvent) => void;
    onFocus: () => void;
    onBlur: () => void;
  };
}

export interface NodeEvents {
  onHover: (key: string | undefined) => void;
  /** A key pressed on a node: an arrow moves the focus to the nearest one that way. */
  onMove: (event: KeyboardEvent, from: PlacedNode) => void;
  /** Pans the node that takes the focus into view. */
  onReveal: (box: Box) => void;
}

export function handlersOf(
  placed: PlacedNode,
  { onHover, onMove, onReveal }: NodeEvents,
): NodeHandlers {
  // Hover is a mouse's: a touch screen focuses by tapping (the selection).
  const hoverWith = (key: string | undefined) => (event: PointerEvent) => {
    if (event.pointerType !== 'touch') {
      onHover(key);
    }
  };
  return {
    hover: { onPointerEnter: hoverWith(placed.key), onPointerLeave: hoverWith(undefined) },
    link: {
      onKeyDown: (event) => onMove(event, placed),
      onFocus: () => {
        onReveal(clickBox(placed));
        onHover(placed.key);
      },
      onBlur: () => onHover(undefined),
    },
  };
}

/** The link over a node's face. While a spotlight root is being picked, a click picks instead. */
export function NodeLink({
  node,
  canvas,
  children,
  ...linkProps
}: NodeHandlers['link'] & {
  node: AtlasNode;
  canvas: CanvasProps;
  children: ReactNode;
  className: string;
  title: string;
  'aria-label': string;
}) {
  const { ws } = useScope();
  const navigate = useNavigate();
  const { key } = node;
  const onClick = (event: MouseEvent<HTMLAnchorElement>) => {
    if (canvas.onPick !== undefined) {
      event.preventDefault();
      canvas.onPick(key);
      return;
    }
    if (!(event.metaKey || event.ctrlKey)) {
      canvas.onSelect(key);
      return;
    }
    event.preventDefault();
    void navigate({
      to: '/w/$ws/e/$key',
      params: { ws, key },
      // `prev` is the current route's search, already parsed by its `validateSearch`; the target
      // route parses what this returns, so re-parsing here would only load the schemas.
      search: (prev: unknown) => carried(prev as ShellSearch),
    });
  };
  return (
    <Link
      {...linkProps}
      aria-current={canvas.selected === key ? 'true' : undefined}
      to="/w/$ws"
      params={{ ws }}
      search={(prev: unknown) => atMap(prev as ShellSearch, key)}
      resetScroll={false}
      onClick={onClick}
      // A card drills into its interior on a double click (the map card has the button).
      onDoubleClick={(event) => {
        if (!node.interior || canvas.onPick !== undefined) {
          return;
        }
        event.preventDefault();
        canvas.onDrill(key);
      }}
      draggable={false}
      data-atlas-key={key}
    >
      {children}
    </Link>
  );
}

/** A card of a scoped level. */
export function NodeCard({
  placed,
  node,
  card,
  canvas,
  highlighting,
  litKeys,
  forbidRole,
  handlers,
}: {
  placed: PlacedNode;
  node: AtlasNode;
  card: Card;
  canvas: CanvasProps;
  highlighting: boolean;
  litKeys: ReadonlySet<string>;
  forbidRole: ForbidRole | undefined;
  handlers: NodeHandlers;
}) {
  const { key } = node;
  const state = stateOf(canvas, key, forbidRole);
  const { spot, selected } = state;
  const forbidden = forbidRole === 'forbidden';
  return (
    <div
      className={clsx(
        'absolute flex items-stretch border-[1.5px]',
        cardBorder(node.entity.kind, forbidden, node.stub, spot),
        cardFill(spot, forbidden, node.stub),
        dim(canvas, key, highlighting, litKeys),
        selected && 'outline-[1.5px] outline-accent outline-offset-[3px]',
      )}
      style={place(placed.box)}
      data-atlas-node
      data-lit={litState(highlighting, highlighting && litKeys.has(key))}
      data-forbid={forbidRole}
      data-spot={spot}
      {...handlers.hover}
    >
      <NodeTags state={state} />
      <NodeLink
        {...handlers.link}
        node={node}
        canvas={canvas}
        title={card.lines.join(' ')}
        aria-label={nodeLabel(node, card, state)}
        className="flex min-w-0 flex-1 items-start gap-1.5 px-2.5 py-[3.5px] outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent"
      >
        <NodeFace node={node} card={card} spot={spot} />
      </NodeLink>
    </div>
  );
}

/** A card's mark and trust glyphs, tagged on its top edge so they never take a title's room. */
function Corner({ marks, trust }: { marks?: NodeMarks; trust: readonly TrustMark[] }) {
  const shown =
    trust.length > 0 ||
    (marks !== undefined && (marks.findings > 0 || marks.diff !== undefined || marks.pinned));
  if (!shown) {
    return null;
  }
  return (
    <span className="pointer-events-none absolute -top-2 right-2 z-10 flex h-4 items-center bg-ground px-0.5 text-ink">
      <Glyphs marks={marks} trust={trust} />
    </span>
  );
}

/** A node's mark glyphs (finding, diff letter, pin) and trust glyphs. */
export function Glyphs({ marks, trust }: { marks?: NodeMarks; trust: readonly TrustMark[] }) {
  if (marks === undefined && trust.length === 0) {
    return null;
  }
  return (
    <span aria-hidden className="flex shrink-0 items-center gap-0.5">
      {marks !== undefined && marks.findings > 0 && <HazardSwatch />}
      {marks?.diff !== undefined && (
        <span className="t-mono-s bg-invert px-0.5 text-on-invert">{DIFF_LETTER[marks.diff]}</span>
      )}
      {marks?.pinned === true && <PushPinSimpleIcon size={12} />}
      {trust.map((trustMark) => (
        <span key={trustMark}>{TRUST_ICON[trustMark]}</span>
      ))}
    </span>
  );
}
