// One node of the atlas: a card, or an open container's title and controls on its frame. The
// card is the map's link: a click selects its entity, cmd/ctrl-click opens the entity's page, and
// a double click drills into its interior.
import {
  ArrowRightIcon,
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
import type { CSSProperties, KeyboardEvent, MouseEvent, ReactNode } from 'react';
import { layerOf } from '../ael/keys';
import { DIFF_LETTER } from '../ael/marks';
import { atMap, carried } from '../ael/moves';
import type { ShellSearch } from '../ael/search';
// Each atom from its own module, not the `../atoms` barrel: the barrel also loads `Ref` and
// `FileLink`, which load the search schemas (zod), and the front page draws this map without them.
import { HazardSwatch } from '../atoms/HazardSwatch';
import { KindIcon } from '../atoms/KindIcon';
import { layerText } from '../atoms/layer';
import { useScope } from '../atoms/scope';
import type { CanvasProps } from './Canvas';
import type { PlacedNode } from './elk';
import type { ForbidRole, NodeMarks, SpotClass, TrustMark } from './focus';
import { markWords, spotClass } from './focus';
import type { Card } from './geometry';
import { partsText } from './geometry';
import type { Surface } from './nodeStyle';
import {
  cardBorder,
  cardFill,
  clickBox,
  dim,
  frameDim,
  ICON_TONE,
  LAYER_BORDER,
  litState,
  place,
  SPOT_FILL,
} from './nodeStyle';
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
interface NodeState {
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

const stateOf = (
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
function nodeLabel(node: AtlasNode, card: Card, state: NodeState): string {
  const { spot, essential, marks, trust, steps, forbidRole } = state;
  const title = card.lines.join(' ');
  return [
    card.owner === undefined ? title : `${card.owner} / ${title}`,
    node.entity.kind,
    node.stub ? 'outside' : undefined,
    node.parts === undefined ? undefined : partsText(node.parts),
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

/**
 * An open container's notches: its title and its controls, cut into the frame's top edge. Each
 * shows the surface outside above the edge and the body below it, unless Spotlight fills it.
 * A notch stays opaque when the container fades, so no edge shows through its title: its body
 * half takes the faded frame's colour, and only its ink fades.
 */
function notchOf(
  { body, outer }: Surface,
  spot: SpotClass | undefined,
  { faded, frameFaded }: { faded: boolean; frameFaded: boolean },
): { className: string; style: CSSProperties | undefined } {
  const ink = faded && '*:opacity-20';
  if (spot !== undefined && spot !== 'out') {
    return { className: clsx(SPOT_FILL[spot], ink), style: undefined };
  }
  const below = frameFaded
    ? `color-mix(in oklab, var(${body}) 35%, var(${outer}))`
    : `var(${body})`;
  return {
    className: clsx('bg-(image:--notch) text-ink', ink),
    style: { '--notch': `linear-gradient(var(${outer}) 50%, ${below} 50%)` } as CSSProperties,
  };
}

/** A node's kind icon, title lines and part counts. */
function NodeFace({
  node,
  card,
  spot,
  container,
}: {
  node: AtlasNode;
  card: Card;
  spot: SpotClass | undefined;
  container: boolean;
}) {
  const { kind } = node.entity;
  const inverse = spot === 'root' || spot === 'kept';
  const textTone = clsx(!inverse && 'text-secondary');
  const iconTone = spot === undefined ? undefined : ICON_TONE[spot];
  return (
    <>
      <KindIcon kind={kind} className={clsx('shrink-0', !container && 'mt-0.5', iconTone)} />
      <span className="flex min-w-0 flex-1 flex-col">
        {(card.kind !== undefined || card.owner !== undefined) && (
          <span className="t-note truncate leading-[18px]">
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
            className={clsx('truncate leading-[18px]', card.mono ? 't-mono' : 't-strong')}
          >
            {line}
          </span>
        ))}
        {node.parts !== undefined && (
          <span
            className={clsx(
              't-mono flex items-center gap-2.5 whitespace-nowrap leading-4',
              textTone,
            )}
          >
            <span>{partsText(node.parts)}</span>
            {(node.rolled?.uses ?? 0) > 0 && (
              <span className="flex items-center gap-[3px]">
                <ArrowRightIcon size={12} aria-hidden />
                {node.rolled?.uses}
              </span>
            )}
            {(node.rolled?.forbids ?? 0) > 0 && (
              <span className={clsx('flex items-center gap-[3px]', !inverse && 'text-forbid')}>
                <ProhibitIcon size={12} aria-hidden />
                {node.rolled?.forbids}
              </span>
            )}
          </span>
        )}
      </span>
    </>
  );
}

/** The outlines around a node (essential to the spotlight, selected) and its forbidden badge. */
function NodeOutlines({ placed, state }: { placed: PlacedNode; state: NodeState }) {
  const container = placed.label !== undefined;
  /** From the title's box, which these are positioned in, to the whole container's bottom. */
  const overhang = clickBox(placed).h - placed.box.h;
  return (
    <>
      {state.essential && (
        <span
          aria-hidden
          className="pointer-events-none absolute -inset-[5px] border-[1.5px] border-ink"
          style={container ? { bottom: overhang - 5 } : undefined}
        />
      )}
      {state.selected && container && (
        // Around the whole container, its notched title included.
        <span
          aria-hidden
          className="pointer-events-none absolute inset-0 outline-[1.5px] outline-accent outline-offset-[3px]"
          style={{ bottom: overhang }}
        />
      )}
      {state.forbidRole === 'forbidden' && !container && (
        <span
          aria-hidden
          className="pointer-events-none absolute -top-2 -right-2 z-10 flex size-[18px] items-center justify-center border border-forbid bg-forbid-tint text-forbid"
        >
          <ProhibitIcon size={11} weight="bold" aria-hidden />
        </span>
      )}
    </>
  );
}

/** The tags on a node's edges: its findings' hazard strip, its flow steps, its glyphs. */
function NodeTags({ state, container }: { state: NodeState; container: boolean }) {
  const { marks, steps, trust, forbidRole } = state;
  return (
    <>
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
      {forbidRole !== 'forbidden' && (
        <Corner
          marks={marks}
          trust={trust}
          place={container ? 'right-[4.5rem] bg-(image:--notch)' : undefined}
        />
      )}
    </>
  );
}

/** Opens or closes a container in place, and drills into an open one. */
function NodeControls({
  node,
  title,
  container,
  onToggle,
  onDrill,
}: {
  node: AtlasNode;
  title: string;
  container: boolean;
  onToggle: CanvasProps['onToggle'];
  onDrill: CanvasProps['onDrill'];
}) {
  const open = node.open === true;
  const button = clsx(
    'touch-hit flex w-7 shrink-0 items-center justify-center',
    container
      ? 'hover:bg-selection'
      : clsx('border-l-[1.5px]', LAYER_BORDER[layerOf(node.entity.kind)], 'hover:bg-selection'),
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

/** The link over a node's face. While a spotlight root is being picked, a click picks instead. */
function NodeLink({
  node,
  canvas,
  children,
  ...linkProps
}: {
  node: AtlasNode;
  canvas: CanvasProps;
  children: ReactNode;
  className: string;
  title: string;
  'aria-label': string;
  'aria-current': 'true' | undefined;
  onFocus: () => void;
  onBlur: () => void;
  onKeyDown: (event: KeyboardEvent) => void;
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
      to="/w/$ws"
      params={{ ws }}
      search={(prev: unknown) => ({
        ...atMap(prev as ShellSearch, key),
        spec: undefined,
      })}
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

export function NodeCard({
  placed,
  surface,
  node,
  card,
  canvas,
  highlighting,
  litKeys,
  forbidRole,
  onHover,
  onKeyDown,
  onFocus,
}: {
  placed: PlacedNode;
  /** An open container's body and the surface around it, as colour variables. */
  surface: Surface | undefined;
  node: AtlasNode;
  card: Card;
  canvas: CanvasProps;
  highlighting: boolean;
  litKeys: ReadonlySet<string>;
  forbidRole: ForbidRole | undefined;
  onHover: (key: string | undefined) => void;
  onKeyDown: (event: KeyboardEvent) => void;
  onFocus: () => void;
}) {
  const { key } = node;
  const { kind } = node.entity;
  const title = card.lines.join(' ');
  const container = placed.label !== undefined;
  const box = clickBox(placed);
  const state = stateOf(canvas, key, forbidRole);
  const { spot, selected } = state;
  const forbidden = forbidRole === 'forbidden';
  const faded = dim(canvas, key, highlighting, litKeys);
  const notch =
    surface === undefined
      ? undefined
      : notchOf(surface, spot, {
          faded: faded !== '',
          frameFaded: frameDim(canvas, key, highlighting) !== '',
        });

  const face = <NodeFace node={node} card={card} spot={spot} container={container} />;
  const tags = <NodeTags state={state} container={container} />;
  const controls = (
    <NodeControls
      node={node}
      title={title}
      container={container}
      onToggle={canvas.onToggle}
      onDrill={canvas.onDrill}
    />
  );
  return (
    <div
      className={clsx(
        'absolute flex items-stretch',
        !container && [
          'border-[1.5px]',
          cardBorder(kind, forbidden, node.stub, spot),
          cardFill(spot, forbidden, node.stub),
          faded,
          selected && 'outline-[1.5px] outline-accent outline-offset-[3px]',
        ],
      )}
      style={container ? { ...place(box), ...notch?.style } : place(box)}
      data-atlas-node
      data-lit={litState(highlighting, highlighting && litKeys.has(key))}
      data-forbid={forbidRole}
      data-spot={spot}
      // Hover is a mouse's: a touch screen focuses by tapping (the selection).
      onPointerEnter={(event) => {
        if (event.pointerType !== 'touch') {
          onHover(key);
        }
      }}
      onPointerLeave={(event) => {
        if (event.pointerType !== 'touch') {
          onHover(undefined);
        }
      }}
    >
      <NodeOutlines placed={placed} state={state} />
      {container ? (
        // An open container's tags hang on its frame's top edge, not on its title's box, and fade
        // with it.
        <span
          aria-hidden
          className={clsx('pointer-events-none absolute inset-x-0 bottom-0', faded)}
          style={{ top: box.h / 2 }}
        >
          {tags}
        </span>
      ) : (
        tags
      )}
      <NodeLink
        node={node}
        canvas={canvas}
        title={title}
        aria-label={nodeLabel(node, card, state)}
        aria-current={selected ? 'true' : undefined}
        onFocus={() => {
          onFocus();
          onHover(key);
        }}
        onBlur={() => onHover(undefined)}
        onKeyDown={onKeyDown}
        className={clsx(
          'flex min-w-0 flex-1 outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent',
          container ? 'items-center pl-2' : 'items-start gap-1.5 px-2.5 py-[3.5px]',
        )}
      >
        {container ? (
          <span className={clsx('flex h-5 min-w-0 items-center gap-1.5 px-1.5', notch?.className)}>
            {face}
          </span>
        ) : (
          face
        )}
      </NodeLink>
      {container ? (
        <span className={clsx('mr-2 flex h-5 self-center', notch?.className)}>{controls}</span>
      ) : (
        controls
      )}
    </div>
  );
}

/** A card's mark and trust glyphs, tagged on its top edge so they never take a title's room. */
function Corner({
  marks,
  trust,
  place: placement = 'right-2 bg-ground',
}: {
  marks?: NodeMarks;
  trust: readonly TrustMark[];
  /** Where the tag sits on the top edge, and what it is cut from. */
  place?: string;
}) {
  const shown =
    trust.length > 0 ||
    (marks !== undefined && (marks.findings > 0 || marks.diff !== undefined || marks.pinned));
  if (!shown) {
    return null;
  }
  return (
    <span
      className={clsx(
        'pointer-events-none absolute -top-2 z-10 flex h-4 items-center px-0.5 text-ink',
        placement,
      )}
    >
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
