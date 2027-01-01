// The system level's boxes: the frame of every open container, and a card for every component and
// interface. A card has its kind's icon, its name, a closed container's facts, and what it says of
// itself where the map has the room. A facet's colour belongs to the kind alone: borders and lines
// are neutral. The selection recedes what it does not touch to a name on the plate, so a relation is
// never read by its colour alone.
import { clsx } from 'clsx';
import type { CSSProperties } from 'react';
import { match, P } from 'ts-pattern';
import type { EntityKind } from '../ael/keys';
import { KindIcon } from '../atoms/KindIcon';
import { layerText } from '../atoms/layer';
import type { CanvasProps } from './Canvas';
import type { PlacedNode } from './elk';
import type { NodeFocus, SpotClass } from './focus';
import type { Card } from './geometry';
import type { NodeEvents, NodeHandlers, NodeState } from './NodeCard';
import { Facts, Glyphs, handlersOf, NodeControls, NodeLink, nodeLabel, stateOf } from './NodeCard';
import { clickBox, containerSurfaces, litState, place } from './nodeStyle';
import type { AtlasNode } from './projection';

/** How a box stands out: the first that holds of these. */
type Look =
  | Exclude<SpotClass, 'out'>
  | 'selected'
  | 'hovered'
  | 'forbidden'
  | 'lit'
  | 'receded'
  | 'external'
  | 'resting';

const LOOK: Record<Look, { border: string; text: string; fill: string | undefined }> = {
  root: { border: 'border-invert', text: 'text-on-invert', fill: '--ael-invert' },
  kept: { border: 'border-rail', text: 'text-bar', fill: '--ael-yellow' },
  related: {
    border: 'border-rail border-dashed',
    text: 'text-secondary',
    fill: '--ael-ground',
  },
  selected: { border: 'border-accent', text: 'text-ink', fill: '--ael-selection' },
  hovered: { border: 'border-ink', text: 'text-ink', fill: '--ael-selection' },
  forbidden: { border: 'border-forbid/50', text: 'text-ink', fill: '--ael-forbid-tint' },
  lit: { border: 'border-ink', text: 'text-ink', fill: '--ael-raised' },
  receded: { border: 'border-resting', text: 'text-secondary', fill: undefined },
  external: { border: 'border-rail', text: 'text-secondary', fill: undefined },
  resting: { border: 'border-resting', text: 'text-ink', fill: '--ael-raised' },
};

export interface SystemProps {
  canvas: CanvasProps;
  atlasNodes: ReadonlyMap<string, AtlasNode>;
  focus: NodeFocus;
  /** The node under the pointer or the keyboard's focus. */
  hovered: string | undefined;
  /** Something is selected: what it does not touch recedes. */
  fading: boolean;
}

function lookOf(
  { canvas, focus, hovered, fading }: SystemProps,
  key: string,
  external: boolean,
): Look {
  const spot =
    canvas.spotlight === undefined ? undefined : (canvas.spotlight.classes.get(key) ?? 'out');
  return match({
    spot,
    selected: canvas.selected === key,
    hovered: hovered === key,
    forbidden: focus.forbids.get(key) === 'forbidden',
    lit: focus.litKeys.has(key),
    fading,
    external,
  })
    .returnType<Look>()
    .with({ spot: 'out' }, () => 'receded')
    .with({ spot: P.string }, ({ spot: spotClass }) => spotClass as Exclude<SpotClass, 'out'>)
    .with({ selected: true }, () => 'selected')
    .with({ hovered: true }, () => 'hovered')
    .with({ forbidden: true }, () => 'forbidden')
    .with({ lit: true }, () => 'lit')
    .with({ fading: true }, () => 'receded')
    .with({ external: true }, () => 'external')
    .otherwise(() => 'resting');
}

const fillStyle = (fill: string | undefined): CSSProperties =>
  fill === undefined ? {} : { backgroundColor: `var(${fill})` };

/** What stands across an edge: `outer` above the line, `inner` below it. */
const notchStyle = (outer: string, inner: string | undefined): CSSProperties => ({
  backgroundImage: `linear-gradient(var(${outer}) 50%, var(${inner ?? outer}) 50%)`,
});

/** The frame of each open container, under the lines. */
export function SystemFrames(system: SystemProps) {
  const { nodes } = system.canvas.drawing.geometry;
  const surfaces = containerSurfaces(nodes, system.atlasNodes);
  return nodes.map((node) => {
    const { key } = node;
    const surface = surfaces.get(key);
    if (surface === undefined) {
      return null;
    }
    const look = lookOf(system, key, false);
    const quiet = look === 'resting' || look === 'receded' || look === 'related';
    return (
      <div
        key={key}
        aria-hidden
        className={clsx(
          'pointer-events-none absolute border',
          quiet ? 'border-rail' : LOOK[look].border,
        )}
        style={{
          ...place(node.box),
          backgroundColor: `var(${surface.body})`,
        }}
      />
    );
  });
}

/** Every card and open container's title, in the drawing's order: Tab goes down the ranks. */
export function SystemNodes({ events, ...system }: SystemProps & { events: NodeEvents }) {
  const { canvas, atlasNodes, focus } = system;
  const { geometry, cards } = canvas.drawing;
  const surfaces = containerSurfaces(geometry.nodes, atlasNodes);
  return geometry.nodes.map((placed) => {
    const { key } = placed;
    const node = atlasNodes.get(key);
    const card = cards.get(key);
    if (node === undefined || card?.tile === undefined) {
      return null;
    }
    const outer = surfaces.get(placed.parent ?? '')?.body ?? '--ael-ground';
    const state = stateOf(canvas, key, focus.forbids.get(key));
    const look = lookOf(system, key, card.tile.external);
    const lit = litState(focus.litKeys.size > 0, focus.litKeys.has(key));
    const shared = {
      placed,
      node,
      card,
      canvas,
      state,
      look,
      lit,
      outer,
      ...handlersOf(placed, events),
    };
    return placed.label === undefined ? (
      <TileCard key={key} {...shared} />
    ) : (
      <TileTitle key={key} {...shared} body={surfaces.get(key)?.body} />
    );
  });
}

interface TileProps extends NodeHandlers {
  placed: PlacedNode;
  node: AtlasNode;
  card: Card;
  canvas: CanvasProps;
  state: NodeState;
  look: Look;
  lit: 'lit' | 'faded' | undefined;
  /** The surface it stands on, as a colour variable. */
  outer: string;
}

const FOCUS_RING = 'outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent';

/** A component, or a closed container with its facts and the button that opens it. */
function TileCard(props: TileProps) {
  const { placed, node, card, canvas, state, look, outer } = props;
  const { border, text, fill } = LOOK[look];
  const title = card.tile?.title ?? node.key;
  const external = card.tile?.external === true;
  return (
    <div
      className={clsx(
        'absolute flex items-stretch border',
        border,
        text,
        external && 'border-dashed',
      )}
      style={{ ...place(placed.box), ...fillStyle(fill) }}
      data-atlas-node
      data-lit={props.lit}
      data-forbid={state.forbidRole}
      data-spot={state.spot}
      {...props.hover}
    >
      <TileTags state={state} outer={outer} fill={fill} />
      <NodeLink
        {...props.link}
        node={node}
        canvas={canvas}
        title={title}
        aria-label={nodeLabel(node, card, state)}
        className={clsx(
          'flex min-w-0 flex-1 px-3.5',
          card.tile?.statement === undefined ? 'items-center' : 'items-start py-2.5',
          FOCUS_RING,
        )}
      >
        <CardFace node={node} card={card} look={look} />
      </NodeLink>
      <NodeControls node={node} title={title} onToggle={canvas.onToggle} onDrill={canvas.onDrill} />
    </div>
  );
}

/** An open container's title and controls, notched into its frame's top edge. */
function TileTitle(props: TileProps & { body: string | undefined }) {
  const { placed, node, card, canvas, state, look, outer, body } = props;
  const title = card.tile?.title ?? node.key;
  const marked = look === 'resting' || look === 'receded' || look === 'lit' || look === 'forbidden';
  const { text, fill } = LOOK[look];
  const notch = marked ? notchStyle(outer, body) : fillStyle(fill);
  return (
    <div
      className={clsx('absolute flex items-center', text)}
      style={place(clickBox(placed))}
      data-atlas-node
      data-lit={props.lit}
      data-forbid={state.forbidRole}
      data-spot={state.spot}
      {...props.hover}
    >
      <NodeLink
        {...props.link}
        node={node}
        canvas={canvas}
        title={title}
        aria-label={nodeLabel(node, card, state)}
        className={clsx('flex min-w-0 items-center pl-2', FOCUS_RING)}
      >
        <span
          className={clsx(
            'flex h-5 min-w-0 items-center gap-1.5 px-1.5',
            card.mono ? 't-mono' : 't-strong',
          )}
          style={notch}
        >
          <KindIcon
            kind={node.entity.kind}
            className={clsx('shrink-0', kindTone(node.entity.kind, look))}
          />
          <span className="truncate">{card.lines[0]}</span>
          <Glyphs marks={state.marks} trust={state.trust} />
          {state.steps !== undefined && <Steps steps={state.steps} />}
        </span>
      </NodeLink>
      <span
        className="mr-2 -ml-px flex h-5 shrink-0 text-secondary"
        style={notchStyle(outer, body)}
      >
        <NodeControls
          node={node}
          title={title}
          onToggle={canvas.onToggle}
          onDrill={canvas.onDrill}
        />
      </span>
    </div>
  );
}

/** A kind's colour: its facet's, but on a filled or a receded box that box's own ink. */
const kindTone = (kind: EntityKind, look: Look): string =>
  look === 'root' || look === 'kept' || look === 'receded' ? 'text-current' : layerText(kind);

/** What a card shows: its kind's icon, its title, a closed container's facts, and its statement. */
function CardFace({ node, card, look }: { node: AtlasNode; card: Card; look: Look }) {
  const { kind } = node.entity;
  const statement = card.tile?.statement;
  const filled = look === 'root' || look === 'kept';
  const muted = filled ? 'text-current' : 'text-secondary';
  return (
    <span className="flex min-w-0 flex-1 flex-col">
      <span className="flex min-w-0 items-center gap-1.5">
        <KindIcon kind={kind} className={clsx('shrink-0', kindTone(kind, look))} />
        {card.lines.map((line) => (
          <span key={line} className={clsx('truncate', card.mono ? 't-mono' : 't-strong')}>
            {line}
          </span>
        ))}
      </span>
      {node.parts !== undefined && (
        <Facts node={node} tone={muted} plain={filled} className="mt-1 h-[15px]" />
      )}
      {statement !== undefined && look !== 'receded' && (
        <span className={clsx('t-label row-map pt-1', muted)}>{statement}</span>
      )}
    </span>
  );
}

const Steps = ({ steps }: { steps: readonly number[] }) => (
  <span aria-hidden className="t-note bg-invert px-1 font-medium text-on-invert">
    {steps.join(', ')}
  </span>
);

/** What hangs on a card's edges: findings, flow steps, marks and trust, and the spotlight's ring. */
function TileTags({
  state,
  outer,
  fill,
}: {
  state: NodeState;
  outer: string;
  fill: string | undefined;
}) {
  const { marks, trust, steps, essential } = state;
  const glyphs =
    trust.length > 0 ||
    (marks !== undefined && (marks.findings > 0 || marks.diff !== undefined || marks.pinned));
  return (
    <>
      {essential && (
        <span
          aria-hidden
          className="pointer-events-none absolute -inset-[4px] border-[1.5px] border-ink"
        />
      )}
      {marks !== undefined && marks.findings > 0 && (
        <span aria-hidden className="hazard pointer-events-none absolute inset-y-0 left-0 w-1" />
      )}
      {steps !== undefined && (
        <span className="pointer-events-none absolute -top-2 -left-1.5 z-10 flex">
          <Steps steps={steps} />
        </span>
      )}
      {glyphs && (
        <span
          className="pointer-events-none absolute -top-[9px] right-1.5 z-10 flex h-4 items-center px-1 text-ink"
          style={notchStyle(outer, fill)}
        >
          <Glyphs marks={marks} trust={trust} />
        </span>
      )}
    </>
  );
}
