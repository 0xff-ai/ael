// The atlas canvas: a drawing's boxes in HTML and its lines in SVG, under a pan and zoom of its own.
// Each level draws its own boxes and lines: the system level in `SystemNodes` and `SystemEdges`, one
// component's interior in `NodeCard` and the lines below. A drawing opens whole where its names then
// read, else at the least scale where they do. Cards are the map's links: a click selects the entity
// in place, cmd/ctrl-click opens its page, a double click drills into its interior; a closed container
// expands in one click, an open one collapses (its title drills in too). A hover, a focus or a
// selection lights a node's own edges. Emphasis only restyles what is drawn, so nothing here moves a
// node.
import { MinusIcon, PlusIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { KeyboardEvent, MouseEvent, PointerEvent, ReactNode, RefObject } from 'react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { match } from 'ts-pattern';
import type { Graph } from '../ael/graph';
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs, overlaps, STROKE } from '../diagrams/geometry';
import type { EdgePaint } from './EdgeLine';
import { EdgeLine, REL_LABEL } from './EdgeLine';
import type { PlacedNode } from './elk';
import type { Highlight, NodeMarks, Spotlight, TrustMark } from './focus';
import type { AtlasDrawing } from './geometry';
import { nodeTitle } from './geometry';
import type { NodeEvents } from './NodeCard';
import { handlersOf, NodeCard } from './NodeCard';
import { clickBox, outOfSpot, place } from './nodeStyle';
import type { AtlasEdge, AtlasNode } from './projection';
import { nodesByKey } from './projection';
import { SystemEdges } from './SystemEdges';
import type { SystemProps } from './SystemNodes';
import { SystemFrames, SystemNodes } from './SystemNodes';
import { FRAME_HEAD } from './scopeLayout';
import type { Inset } from './usePanZoom';
import { isPrimaryPress, usePanZoom } from './usePanZoom';
import { DESKTOP_FIT_K, LEGIBLE_K, MAX_K, MIN_K, SYSTEM_K } from './view';

export interface CanvasProps {
  graph: Graph;
  drawing: AtlasDrawing;
  highlight: Highlight;
  /** Keep the entire highlight lit regardless of hover or selection. */
  fixed?: boolean;
  /** Flow step numbers drawn (the flows overlay). */
  steps: boolean;
  spotlight?: Spotlight;
  marks: ReadonlyMap<string, NodeMarks>;
  /** Trust glyphs per node and the edges crossing privilege levels (the trust overlay). */
  trust?: { glyphs: ReadonlyMap<string, readonly TrustMark[]>; crossings: ReadonlySet<string> };
  /** The drawn node standing for the reader's place. */
  selected?: string;
  /** The system level: the node the highlight previews. Its relations show and nothing recedes. */
  previewed?: string;
  /** Picking a spotlight root: a node click picks instead of selecting. */
  onPick?: (key: string) => void;
  onHover: (key: string | undefined) => void;
  /** A plain click on a node, or on the background (`undefined`). */
  onSelect: (key: string | undefined) => void;
  onDrill: (component: string) => void;
  /** Open or close a container in place. */
  onToggle: (container: string, open: boolean) => void;
  label: string;
  /** Viewport edges the floating chrome covers: fitting and revealing keep clear of them. */
  inset?: Inset;
  /** Where the zoom controls sit: the top band's right end, or the bottom left (a phone). */
  controls?: 'top' | 'bottom';
  /** A bar under the drawing, with the zoom controls at its right end, wherever `controls` says. */
  status?: ReactNode;
}

/** The height of the bar under the drawing, with a mouse's buttons or a finger's. */
export const STATUS_H = { top: 29, bottom: 37 } as const;

const STEP_K = 1.25;
const NO_INSET: Inset = { top: 0, right: 0, bottom: 0, left: 0 };

const nodeElement = (viewport: HTMLElement | null, key: string) =>
  viewport?.querySelector<HTMLElement>(`[data-atlas-key="${CSS.escape(key)}"]`);

/**
 * Clicks on the background and beside a node. Focus pans a node into view during the press, so
 * the release can land beside it, and the click then reaches the viewport rather than the node: a
 * press that began on a node clicks that node, wherever the release lands.
 */
function useBackgroundClick(
  viewportRef: RefObject<HTMLElement | null>,
  onSelect: CanvasProps['onSelect'],
) {
  // Where the press behind the next click began: a node's key, one of a node's own buttons
  // (null), or the background (undefined).
  const pressedOn = useRef<string | null | undefined>(undefined);
  const onPress = (event: PointerEvent) => {
    if (!isPrimaryPress(event)) {
      return;
    }
    const target = event.target instanceof Element ? event.target : null;
    pressedOn.current =
      target?.closest('[data-atlas-node]') == null
        ? undefined
        : (target.closest<HTMLElement>('[data-atlas-key]')?.dataset.atlasKey ?? null);
  };
  const onClick = (event: MouseEvent) => {
    const from = pressedOn.current;
    pressedOn.current = undefined;
    if (event.target instanceof Element && event.target.closest('[data-atlas-node]') !== null) {
      return;
    }
    if (from === undefined) {
      onSelect(undefined);
    } else if (from !== null) {
      nodeElement(viewportRef.current, from)?.click();
    }
  };
  return { onPress, onClick };
}

/** How far apart two spans are; 0 when they overlap. */
const gapBetween = (aStart: number, aEnd: number, bStart: number, bEnd: number): number =>
  Math.max(0, aStart - bEnd, bStart - aEnd);

/**
 * The nearest node to `from` whose centre lies towards `dir`, from edge to edge: one straight ahead
 * wins over one beside, and of several straight ahead the one whose centre is nearest.
 */
function nearestNode(
  nodes: readonly PlacedNode[],
  from: PlacedNode,
  dir: Point,
): PlacedNode | undefined {
  const box = clickBox(from);
  const origin = centreOf(box);
  const [nearest] = nodes
    .filter((node) => node.key !== from.key)
    .map((node) => {
      const other = clickBox(node);
      const centre = centreOf(other);
      const dx = centre.x - origin.x;
      const dy = centre.y - origin.y;
      const across = gapBetween(box.x, box.x + box.w, other.x, other.x + other.w);
      const down = gapBetween(box.y, box.y + box.h, other.y, other.y + other.h);
      const [ahead, beside] = dir.x === 0 ? [down, across] : [across, down];
      return {
        node,
        towards: dx * dir.x + dy * dir.y,
        score: ahead + beside * 2 + Math.hypot(dx, dy) / 100,
      };
    })
    .filter(({ towards }) => towards > 1)
    .sort((a, b) => a.score - b.score);
  return nearest?.node;
}

export function Canvas(props: CanvasProps) {
  const { geometry, projection } = props.drawing;
  const { onHover, highlight, onSelect } = props;
  const inset = props.inset ?? NO_INSET;
  const ofSystem = projection.level.kind === 'system';
  const floor = match({ phone: props.controls === 'bottom', ofSystem })
    .with({ phone: true }, () => LEGIBLE_K)
    .with({ ofSystem: true }, () => SYSTEM_K)
    .otherwise(() => DESKTOP_FIT_K);
  const { viewportRef, view, gestures, reveal, zoomBy, fit, reset } = usePanZoom(
    geometry,
    inset,
    floor,
  );
  const background = useBackgroundClick(viewportRef, onSelect);

  const placed = useMemo(() => new Map(geometry.nodes.map((n) => [n.key, n])), [geometry]);
  const atlasNodes = useMemo(() => nodesByKey(projection.nodes), [projection]);
  // The selected node stays in view, also when its card narrows the clear area.
  const selectedBox = props.selected === undefined ? undefined : placed.get(props.selected);
  useEffect(() => {
    if (selectedBox !== undefined) {
      reveal(clickBox(selectedBox));
    }
  }, [selectedBox, reveal]);

  const highlighting = highlight.keys.size > 0;
  const [hovered, setHovered] = useState<string>();
  // At the system level the selection holds while the pointer moves over the rest.
  const lead = ofSystem ? (props.selected ?? props.previewed) : (hovered ?? props.selected);
  const anchor = props.fixed === true ? undefined : lead;
  const frameTitle =
    projection.level.kind === 'scope'
      ? nodeTitle(props.graph, projection.level.component)
      : undefined;
  const edgeProps = { ...props, highlighting, anchor };
  const system: SystemProps = {
    canvas: props,
    atlasNodes,
    hovered,
    fading: highlighting && props.previewed === undefined,
  };
  const moveFocus = (event: KeyboardEvent, from: PlacedNode) => {
    const dir = ARROWS[event.key];
    const next = dir && nearestNode(geometry.nodes, from, dir);
    if (next === undefined) {
      return;
    }
    event.preventDefault();
    nodeElement(viewportRef.current, next.key)?.focus({ preventScroll: true });
  };
  const events: NodeEvents = {
    onHover: (key) => {
      setHovered(key);
      onHover(key);
    },
    onMove: moveFocus,
    onReveal: reveal,
  };
  const zoom = {
    onIn: () => zoomBy(STEP_K),
    onOut: () => zoomBy(1 / STEP_K),
    onFit: fit,
    onReset: reset,
    zoom: view.k,
  };

  return (
    <div className="relative flex h-full w-full flex-col">
      <section
        ref={viewportRef}
        aria-label={props.label}
        onPointerDown={(event) => {
          background.onPress(event);
          gestures.onPointerDown(event);
        }}
        onPointerMove={gestures.onPointerMove}
        onPointerUp={gestures.onPointerEnd}
        onPointerCancel={gestures.onPointerEnd}
        onClickCapture={gestures.onClickCapture}
        // A click on the background, or Esc, lets the selection go.
        onClick={background.onClick}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            onSelect(undefined);
          }
        }}
        className={clsx(
          'relative min-h-0 w-full flex-1 touch-none select-none overflow-clip',
          props.onPick === undefined
            ? 'cursor-grab active:cursor-grabbing'
            : 'cursor-crosshair outline-[1.5px] outline-accent outline-dashed -outline-offset-4',
        )}
      >
        <div
          data-atlas-view
          data-scale={view.k.toFixed(3)}
          className={clsx(
            'absolute top-0 left-0 origin-top-left',
            view.smooth &&
              'motion-safe:transition-transform motion-safe:duration-200 motion-safe:ease-out',
          )}
          style={{
            width: geometry.width,
            height: geometry.height,
            transform: `translate(${view.x}px, ${view.y}px) scale(${view.k})`,
          }}
        >
          {geometry.frame !== undefined && (
            <div
              aria-hidden
              className="pointer-events-none absolute border-[1.5px] border-ink"
              style={place(geometry.frame)}
            />
          )}
          {ofSystem ? (
            <>
              <SystemFrames {...system} />
              <SystemEdges canvas={props} anchor={anchor} />
            </>
          ) : (
            <Edges {...edgeProps} />
          )}
          {geometry.frame !== undefined && frameTitle !== undefined && (
            // Over the edges: those entering from above pass under the title.
            <span
              aria-hidden
              className={clsx(
                'pointer-events-none absolute bg-ground px-1',
                frameTitle.mono ? 't-mono' : 't-strong',
              )}
              style={{
                left: geometry.frame.x + 10,
                top: geometry.frame.y + 6,
                lineHeight: `${FRAME_HEAD - 12}px`,
              }}
            >
              {frameTitle.text}
            </span>
          )}
          {ofSystem ? (
            <SystemNodes {...system} events={events} />
          ) : (
            <NodeCards
              canvas={props}
              atlasNodes={atlasNodes}
              highlighting={highlighting}
              events={events}
            />
          )}
          {!ofSystem && <EdgeLabels {...edgeProps} />}
        </div>
      </section>
      {props.status === undefined ? (
        <ZoomControls
          {...zoom}
          className="absolute border border-resting bg-raised/95"
          place={
            props.controls === 'top'
              ? { top: 12, right: inset.right + 12 }
              : {
                  // A phone's home bar sits below the sheet: lift the controls clear of it.
                  bottom: `calc(${inset.bottom + 12}px + env(safe-area-inset-bottom, 0px))`,
                  left: 12,
                }
          }
        />
      ) : (
        <footer
          // A phone's home bar takes its own room below the controls.
          className="box-content flex shrink-0 items-stretch border-resting border-t bg-panel pb-[env(safe-area-inset-bottom,0px)]"
          style={{ height: STATUS_H[props.controls ?? 'top'] - 1 }}
        >
          <div className="@container flex min-w-0 flex-1 items-center gap-4 px-3">
            {props.status}
          </div>
          <ZoomControls {...zoom} className="border-resting border-l" />
        </footer>
      )}
    </div>
  );
}

/** Every card of a scoped level. */
function NodeCards({
  canvas,
  atlasNodes,
  highlighting,
  events,
}: {
  canvas: CanvasProps;
  atlasNodes: ReadonlyMap<string, AtlasNode>;
  highlighting: boolean;
  events: NodeEvents;
}) {
  const { geometry, cards } = canvas.drawing;
  return geometry.nodes.map((placedNode) => {
    const { key } = placedNode;
    const node = atlasNodes.get(key);
    const card = cards.get(key);
    if (node === undefined || card === undefined) {
      return null;
    }
    return (
      <NodeCard
        key={key}
        placed={placedNode}
        node={node}
        card={card}
        canvas={canvas}
        highlighting={highlighting}
        handlers={handlersOf(placedNode, events)}
      />
    );
  });
}

const ARROWS: Record<string, Point> = {
  ArrowRight: { x: 1, y: 0 },
  ArrowLeft: { x: -1, y: 0 },
  ArrowDown: { x: 0, y: 1 },
  ArrowUp: { x: 0, y: -1 },
};

const centreOf = (box: Box): Point => ({ x: box.x + box.w / 2, y: box.y + box.h / 2 });

// ---------------------------------------------------------------- edges

type EdgeLayerProps = CanvasProps & {
  highlighting: boolean;
  anchor: string | undefined;
};

interface DrawnEdge {
  edge: AtlasEdge;
  points: readonly Point[];
  lit: boolean;
}

/** Every edge the layout routed, the lit ones over the rest. */
function drawnEdges({ drawing, highlight }: CanvasProps): DrawnEdge[] {
  const routes = new Map(drawing.geometry.edges.map((edge) => [edge.id, edge.points]));
  return drawing.projection.edges
    .flatMap((edge): DrawnEdge[] => {
      const points = routes.get(edge.id);
      return points === undefined ? [] : [{ edge, points, lit: highlight.edges.has(edge.id) }];
    })
    .sort((a, b) => Number(a.lit) - Number(b.lit));
}

interface EdgeState {
  crossing: boolean;
  lit: boolean;
  incoming: boolean;
}

/** An edge's paint: the first row that matches. */
const edgePaint = (edge: EdgeState): EdgePaint =>
  match(edge)
    .returnType<EdgePaint>()
    .with({ crossing: true }, () => 'ink')
    .with({ lit: false }, () => 'railQuiet')
    .with({ incoming: true }, () => 'inkMuted')
    .otherwise(() => 'ink');

/** An edge's stroke width: the first row that matches. */
const edgeWidth = (edge: EdgeState): number =>
  match(edge)
    .with({ crossing: true }, () => STROKE * 2)
    .with({ lit: false }, () => STROKE)
    .with({ incoming: true }, () => STROKE * 1.2)
    .otherwise(() => STROKE * 1.5);

function Edges(edgeProps: EdgeLayerProps) {
  const edges = drawnEdges(edgeProps);
  return (
    <svg
      aria-hidden
      width={edgeProps.drawing.geometry.width}
      height={edgeProps.drawing.geometry.height}
      className="pointer-events-none absolute top-0 left-0 overflow-visible"
    >
      {edges.map(({ edge, points, lit }) => {
        const crossing = edgeProps.trust?.crossings.has(edge.id) ?? false;
        const faded = clsx(
          ((edgeProps.highlighting && !lit) ||
            outOfSpot(edgeProps, edge.src) ||
            outOfSpot(edgeProps, edge.dst)) &&
            'opacity-15',
        );
        const outgoing = edgeProps.anchor !== undefined && edge.src === edgeProps.anchor;
        const incoming =
          edgeProps.anchor !== undefined && edge.dst === edgeProps.anchor && !outgoing;
        const state = { crossing, lit, incoming };
        return (
          <g key={edge.id} className={faded} data-rel={edge.rel} data-lit={lit ? '' : undefined}>
            <EdgeLine
              points={points}
              rel={edge.rel}
              paint={edgePaint(state)}
              width={edgeWidth(state)}
            />
          </g>
        );
      })}
    </svg>
  );
}

const LABEL = { h: 16, char: 6.2, pad: 8 } as const;

/** Labels on a scoped level's lit edges, set in proportional `t-note` clear of nodes. */
function EdgeLabels(edgeProps: EdgeLayerProps) {
  if (!edgeProps.highlighting) {
    return null;
  }
  const lit = drawnEdges(edgeProps).filter((drawn) => drawn.lit);
  if (lit.length === 0) {
    return null;
  }
  const obstacles = edgeProps.drawing.geometry.nodes.map(clickBox);
  const taken: Box[] = [];
  const out: ReactNode[] = [];
  for (const { edge, points } of lit) {
    const text = REL_LABEL[edge.rel];
    const labelWidth = text.length * LABEL.char + LABEL.pad;
    const run = longestRun(points);
    if (run === undefined) {
      continue;
    }
    const [start, end] = run;
    let spot: Box | undefined;
    for (const fraction of [0.5, 0.3, 0.7, 0.2, 0.8]) {
      const cx = start.x + (end.x - start.x) * fraction;
      const cy = start.y + (end.y - start.y) * fraction;
      const box = { x: cx - labelWidth / 2, y: cy - LABEL.h / 2, w: labelWidth, h: LABEL.h };
      if (!obstacles.some((o) => overlaps(o, box)) && !taken.some((o) => overlaps(o, box))) {
        spot = box;
        break;
      }
    }
    if (spot === undefined) {
      continue;
    }
    taken.push(spot);
    out.push(
      <span
        key={edge.id}
        aria-hidden
        data-edge-label={edge.rel}
        className="t-note pointer-events-none absolute z-20 bg-ground/95 text-center text-ink"
        style={{ left: spot.x, top: spot.y, width: spot.w, lineHeight: `${LABEL.h}px` }}
      >
        {text}
      </span>,
    );
  }
  return <>{out}</>;
}

function longestRun(points: readonly Point[]): [Point, Point] | undefined {
  let best: [Point, Point] | undefined;
  let len = -1;
  for (const [segmentStart, segmentEnd] of adjacentPairs(points)) {
    const segmentLength =
      Math.abs(segmentStart.x - segmentEnd.x) + Math.abs(segmentStart.y - segmentEnd.y);
    if (segmentLength > len) {
      len = segmentLength;
      best = [segmentStart, segmentEnd];
    }
  }
  return best;
}

// ---------------------------------------------------------------- controls

function ZoomControls({
  onIn,
  onOut,
  onFit,
  onReset,
  zoom,
  className,
  place: placement,
}: {
  onIn: () => void;
  onOut: () => void;
  onFit: () => void;
  onReset: () => void;
  zoom: number;
  className: string;
  place?: { top?: number; right?: number; bottom?: number | string; left?: number };
}) {
  const button =
    'touch-hit t-label flex h-7 min-w-7 items-center justify-center px-1.5 text-ink hover:bg-selection transition-transform duration-100 ease-out active:scale-[0.97] disabled:active:scale-100 focus-visible:outline-2 focus-visible:outline-accent disabled:text-tertiary pointer-coarse:h-9 pointer-coarse:min-w-9';
  return (
    <div
      role="toolbar"
      aria-label="Zoom"
      className={clsx('flex items-center', className)}
      style={placement}
    >
      <button
        type="button"
        aria-label="Zoom out"
        title="Zoom out"
        onClick={onOut}
        disabled={zoom <= MIN_K}
        className={button}
      >
        <MinusIcon size={14} aria-hidden />
      </button>
      <span className="t-note w-10 text-center tabular-nums" aria-live="polite">
        {Math.round(zoom * 100)}%
      </span>
      <button
        type="button"
        aria-label="Zoom in"
        title="Zoom in"
        onClick={onIn}
        disabled={zoom >= MAX_K}
        className={button}
      >
        <PlusIcon size={14} aria-hidden />
      </button>
      <button type="button" onClick={onFit} className={clsx(button, 'border-resting border-l')}>
        Fit
      </button>
      <button type="button" onClick={onReset} className={clsx(button, 'border-resting border-l')}>
        Reset
      </button>
    </div>
  );
}
