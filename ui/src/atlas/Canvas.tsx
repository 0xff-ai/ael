// The atlas canvas: the layout's geometry drawn as it computed it (SVG edges, HTML cards and
// container frames), full bleed under a pan and zoom of its own. It opens at a scale where every
// title reads (fitted when the drawing fits that way, else from its top at the floor, centred on
// its top rank where the drawing is wider than the screen). Cards are
// the map's links: a click selects the entity in place, cmd/ctrl-click opens its page, a double
// click drills into its interior; a closed container expands in one click, an open one
// collapses (its header drills in too). A
// hover or focus lights a node's own edges (those the resting skeleton leaves out drawn for the
// moment, every lit one labelled) and fades the rest. Emphasis only restyles what is drawn, so
// nothing here moves a node.
import { MinusIcon, PlusIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { KeyboardEvent, MouseEvent, PointerEvent, ReactNode, RefObject } from 'react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { match } from 'ts-pattern';
import type { Graph } from '../ael/graph';
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs, STROKE } from '../diagrams/geometry';
import type { PlacedNode } from './elk';
import { elbow, FRAME_HEAD } from './elk';
import type { Highlight, NodeFocus, NodeMarks, Spotlight, TrustMark } from './focus';
import { nodeFocus } from './focus';
import type { AtlasDrawing } from './geometry';
import { nodeTitle } from './geometry';
import { NodeCard } from './NodeCard';
import {
  clickBox,
  containerSurfaces,
  frameDim,
  LAYER_BORDER,
  layerOfNode,
  outOfSpot,
  place,
} from './nodeStyle';
import type { AtlasEdge, AtlasNode, AtlasRel } from './projection';
import type { Inset } from './usePanZoom';
import { isPrimaryPress, usePanZoom } from './usePanZoom';
import { DESKTOP_FIT_K, LEGIBLE_K, MAX_K, MIN_K } from './view';

export interface CanvasProps {
  graph: Graph;
  drawing: AtlasDrawing;
  /** The edges drawn at rest (the overlays'); a lit node's own edges show besides. */
  edges: readonly AtlasEdge[];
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
}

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

/** Every drawn node by key, containers and their members. */
function nodesByKey(roots: readonly AtlasNode[]): Map<string, AtlasNode> {
  const out = new Map<string, AtlasNode>();
  const walk = (node: AtlasNode) => {
    out.set(node.key, node);
    node.members.forEach(walk);
  };
  roots.forEach(walk);
  return out;
}

/** The nearest node to `from` whose centre lies towards `dir`, favouring the straight line. */
function nearestNode(
  nodes: readonly PlacedNode[],
  from: PlacedNode,
  dir: Point,
): PlacedNode | undefined {
  const origin = centreOf(clickBox(from));
  const [nearest] = nodes
    .filter((node) => node.key !== from.key)
    .map((node) => {
      const centre = centreOf(clickBox(node));
      const dx = centre.x - origin.x;
      const dy = centre.y - origin.y;
      const along = dx * dir.x + dy * dir.y;
      return { node, along, score: along + Math.abs(dx * dir.y - dy * dir.x) * 2 };
    })
    .filter(({ along }) => along > 1)
    .sort((a, b) => a.score - b.score);
  return nearest?.node;
}

export function Canvas(props: CanvasProps) {
  const { geometry, projection } = props.drawing;
  const { onHover, highlight, onSelect } = props;
  const inset = props.inset ?? NO_INSET;
  const floor = props.controls === 'bottom' ? LEGIBLE_K : DESKTOP_FIT_K;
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
  const anchor = props.fixed === true ? undefined : (hovered ?? props.selected);
  const focus = useMemo(
    () => nodeFocus(projection.edges, highlight, anchor),
    [projection.edges, highlight, anchor],
  );
  const frameTitle =
    projection.level.kind === 'scope'
      ? nodeTitle(props.graph, projection.level.component)
      : undefined;
  const edgeProps = { ...props, placed, highlighting, anchor };

  return (
    <div className="relative h-full w-full">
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
          'relative h-full w-full touch-none select-none overflow-clip',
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
          <ContainerFrames canvas={props} atlasNodes={atlasNodes} highlighting={highlighting} />
          <Edges {...edgeProps} />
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
          <NodeCards
            canvas={props}
            viewportRef={viewportRef}
            atlasNodes={atlasNodes}
            highlighting={highlighting}
            focus={focus}
            onHover={(key) => {
              setHovered(key);
              onHover(key);
            }}
            onReveal={reveal}
          />
          <EdgeLabels {...edgeProps} />
        </div>
      </section>
      <ZoomControls
        onIn={() => zoomBy(STEP_K)}
        onOut={() => zoomBy(1 / STEP_K)}
        onFit={fit}
        onReset={reset}
        zoom={view.k}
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
    </div>
  );
}

/** The frame of each open container, under the edges. */
function ContainerFrames({
  canvas,
  atlasNodes,
  highlighting,
}: {
  canvas: CanvasProps;
  atlasNodes: ReadonlyMap<string, AtlasNode>;
  highlighting: boolean;
}) {
  const { nodes } = canvas.drawing.geometry;
  const surfaces = containerSurfaces(nodes, atlasNodes);
  return nodes.map(({ key, label, box }) => {
    const surface = surfaces.get(key);
    if (label === undefined || surface === undefined) {
      return null;
    }
    // The frame starts on its title's centre line: the title is notched into its top edge.
    const line = label.h / 2;
    return (
      <div
        key={key}
        aria-hidden
        className={clsx(
          'pointer-events-none absolute border',
          LAYER_BORDER[layerOfNode(atlasNodes, key)],
          frameDim(canvas, key, highlighting),
        )}
        style={{
          ...place({ ...box, y: box.y + line, h: box.h - line }),
          backgroundColor: `var(${surface.body})`,
        }}
      />
    );
  });
}

/** Every node's card. An arrow key moves the focus to the nearest one that way. */
function NodeCards({
  canvas,
  viewportRef,
  atlasNodes,
  highlighting,
  focus,
  onHover,
  onReveal,
}: {
  canvas: CanvasProps;
  viewportRef: RefObject<HTMLElement | null>;
  atlasNodes: ReadonlyMap<string, AtlasNode>;
  highlighting: boolean;
  focus: NodeFocus;
  onHover: (key: string | undefined) => void;
  onReveal: (box: Box) => void;
}) {
  const { geometry, cards } = canvas.drawing;
  const surfaces = containerSurfaces(geometry.nodes, atlasNodes);
  const moveFocus = (event: KeyboardEvent, from: PlacedNode) => {
    const dir = ARROWS[event.key];
    const next = dir && nearestNode(geometry.nodes, from, dir);
    if (next === undefined) {
      return;
    }
    event.preventDefault();
    nodeElement(viewportRef.current, next.key)?.focus({ preventScroll: true });
  };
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
        surface={surfaces.get(key)}
        node={node}
        card={card}
        canvas={canvas}
        highlighting={highlighting}
        litKeys={focus.litKeys}
        forbidRole={focus.forbids.get(key)}
        onHover={onHover}
        onKeyDown={(event) => moveFocus(event, placedNode)}
        onFocus={() => onReveal(clickBox(placedNode))}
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

/** Dash per relation (SVG `stroke-dasharray`); absent: solid. */
const DASH: Partial<Record<AtlasRel, string>> = {
  forbids: '6 4',
  implements: '1.5 3',
  exposed_on: '1.5 3',
};

type EndMark = 'arrow' | 'prohibit' | 'triangle' | 'square' | 'socket';

/** The glyph at each end: `[at src, at dst]`. */
const ENDS: Record<AtlasRel, [EndMark | undefined, EndMark | undefined]> = {
  uses: [undefined, 'arrow'],
  forbids: [undefined, 'prohibit'],
  implements: [undefined, 'triangle'],
  uses_interface: [undefined, 'socket'],
  calls: [undefined, 'arrow'],
  // Reading flows from the state into the operation.
  reads: ['arrow', undefined],
  writes: [undefined, 'arrow'],
  exposed_on: [undefined, 'triangle'],
};

export const REL_LABEL: Record<AtlasRel, string> = {
  uses: 'uses',
  forbids: 'forbids',
  implements: 'implements',
  uses_interface: 'uses interface',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  exposed_on: 'exposed on',
};

type EdgeLayerProps = CanvasProps & {
  placed: ReadonlyMap<string, PlacedNode>;
  highlighting: boolean;
  anchor: string | undefined;
};

interface DrawnEdge {
  edge: AtlasEdge;
  points: readonly Point[];
  /** Cubic Bezier control points when curving around intermediate boxes instead of orthogonal bends. */
  curve?: { start: Point; c1: Point; c2: Point; end: Point };
  lit: boolean;
  bypass: boolean;
}

/** Whether orthogonal polyline `pts` crosses the interior of any box in `obstacles`. */
function hitsObstacle(pts: readonly Point[], obstacles: readonly Box[]): boolean {
  for (const [segmentStart, segmentEnd] of adjacentPairs(pts)) {
    const minX = Math.min(segmentStart.x, segmentEnd.x);
    const maxX = Math.max(segmentStart.x, segmentEnd.x);
    const minY = Math.min(segmentStart.y, segmentEnd.y);
    const maxY = Math.max(segmentStart.y, segmentEnd.y);
    for (const obstacle of obstacles) {
      if (
        maxX > obstacle.x + 2 &&
        minX < obstacle.x + obstacle.w - 2 &&
        maxY > obstacle.y + 2 &&
        minY < obstacle.y + obstacle.h - 2
      ) {
        return true;
      }
    }
  }
  return false;
}

/** A gentle peripheral Bezier curve between `srcBox` and `dstBox` that bows clear of intermediate boxes. */
function bypassCurve(
  srcBox: Box,
  dstBox: Box,
  obstacles: readonly Box[],
  preferSide?: 'left' | 'right',
): { start: Point; c1: Point; c2: Point; end: Point } {
  const minY = Math.min(srcBox.y, dstBox.y);
  const maxY = Math.max(srcBox.y + srcBox.h, dstBox.y + dstBox.h);
  const between = obstacles.filter((o) => o.y + o.h > minY && o.y < maxY);
  const minLeft = between.reduce((m, o) => Math.min(m, o.x), Math.min(srcBox.x, dstBox.x));
  const maxRight = between.reduce(
    (m, o) => Math.max(m, o.x + o.w),
    Math.max(srcBox.x + srcBox.w, dstBox.x + dstBox.w),
  );
  const midX = (srcBox.x + srcBox.w / 2 + dstBox.x + dstBox.w / 2) / 2;
  const goRight =
    preferSide === undefined ? maxRight - midX <= midX - minLeft : preferSide === 'right';
  const start = { x: goRight ? srcBox.x + srcBox.w : srcBox.x, y: srcBox.y + srcBox.h / 2 };
  const end = { x: goRight ? dstBox.x + dstBox.w : dstBox.x, y: dstBox.y + dstBox.h / 2 };
  // Longer spans bow further out so nested arcs stay concentric instead of crossing.
  const span = Math.abs(end.y - start.y);
  const pad = 18 + Math.min(44, span * 0.09);
  const gutterX = goRight ? maxRight + pad : minLeft - pad;
  return {
    start,
    c1: { x: gutterX, y: start.y },
    c2: { x: gutterX, y: end.y },
    end,
  };
}

/**
 * The edges on show: the resting skeleton the layout routed (those the overlays keep), and,
 * while a node is lit, its own edges: `uses` routed orthogonally (or curved on the right flank
 * when blocked), and outgoing pure `forbids` drawn as hatched coral curves on the left flank.
 */
function drawnEdges(edgeProps: EdgeLayerProps): DrawnEdge[] {
  const routes = new Map(edgeProps.drawing.geometry.edges.map((edge) => [edge.id, edge.points]));
  const resting = new Set(edgeProps.edges.map((edge) => edge.id));
  const allLeafBoxes = edgeProps.drawing.geometry.nodes.filter((n) => n.label === undefined);
  const usedByAnchor = new Set<string>();
  if (edgeProps.anchor !== undefined) {
    for (const edge of edgeProps.drawing.projection.edges) {
      if (
        edge.rel !== 'forbids' &&
        edge.src === edgeProps.anchor &&
        edgeProps.highlight.edges.has(edge.id)
      ) {
        usedByAnchor.add(edge.dst);
      }
    }
  }
  const out: DrawnEdge[] = [];
  for (const edge of edgeProps.drawing.projection.edges) {
    const lit = edgeProps.highlight.edges.has(edge.id);
    const route = routes.get(edge.id);
    if (edge.rel === 'forbids') {
      const showLitForbid =
        lit &&
        (edgeProps.anchor === undefined ||
          (edge.src === edgeProps.anchor && !usedByAnchor.has(edge.dst)));
      if (!showLitForbid && !resting.has(edge.id)) {
        continue;
      }
      const srcPlaced = edgeProps.placed.get(edge.src);
      const dstPlaced = edgeProps.placed.get(edge.dst);
      if (srcPlaced === undefined || dstPlaced === undefined) {
        continue;
      }
      const obstacles = allLeafBoxes
        .filter((n) => n.key !== edge.src && n.key !== edge.dst)
        .map((n) => n.box);
      const curve = bypassCurve(clickBox(srcPlaced), clickBox(dstPlaced), obstacles, 'left');
      out.push({
        edge,
        points: [curve.start, curve.end],
        curve,
        lit: showLitForbid,
        bypass: true,
      });
      continue;
    }
    if (lit) {
      if (route !== undefined && route.length >= 2) {
        out.push({ edge, points: route, lit, bypass: false });
      } else {
        const srcPlaced = edgeProps.placed.get(edge.src);
        const dstPlaced = edgeProps.placed.get(edge.dst);
        if (srcPlaced === undefined || dstPlaced === undefined) {
          continue;
        }
        const pts = elbow(clickBox(srcPlaced), clickBox(dstPlaced));
        const obstacles = allLeafBoxes
          .filter((n) => n.key !== edge.src && n.key !== edge.dst)
          .map((n) => n.box);
        if (hitsObstacle(pts, obstacles)) {
          const curve = bypassCurve(clickBox(srcPlaced), clickBox(dstPlaced), obstacles, 'right');
          out.push({ edge, points: [curve.start, curve.end], curve, lit, bypass: true });
        } else if (pts.length >= 2) {
          out.push({ edge, points: pts, lit, bypass: true });
        }
      }
    } else if (resting.has(edge.id) && route !== undefined && route.length >= 2) {
      out.push({ edge, points: route, lit, bypass: false });
    }
  }
  // Lit edges over the rest.
  return out.sort((a, b) => Number(a.lit) - Number(b.lit));
}

interface EdgeState {
  rel: AtlasRel;
  crossing: boolean;
  lit: boolean;
  bypass: boolean;
  incoming: boolean;
}

/** An edge's paint: the first row that matches. A forbid is coral; any other edge is ink or rail. */
const edgePaint = (edge: EdgeState): EdgePaint =>
  match(edge)
    .returnType<EdgePaint>()
    .with({ rel: 'forbids', crossing: false, lit: false }, () => 'forbidQuiet')
    .with({ rel: 'forbids' }, () => 'forbid')
    .with({ crossing: true }, () => 'ink')
    .with({ lit: false }, () => 'railQuiet')
    .with({ bypass: true }, () => 'inkSoft')
    .with({ incoming: true }, () => 'inkMuted')
    .otherwise(() => 'ink');

/** An edge's stroke width: the first row that matches. */
const edgeWidth = (edge: EdgeState): number =>
  match(edge)
    .with({ crossing: true }, () => STROKE * 2)
    .with({ lit: false }, () => STROKE)
    .with({ bypass: true }, () => STROKE * 1.1)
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
      {edges.map(({ edge, points, curve, lit, bypass }) => {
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
        const state = { rel: edge.rel, crossing, lit, bypass, incoming };
        return (
          <g key={edge.id} className={faded} data-rel={edge.rel} data-lit={lit ? '' : undefined}>
            <EdgeLine
              points={points}
              curve={curve}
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
/** Relations whose geometry already speaks for itself: no redundant text pills on the canvas. */
const SELF_EVIDENT_RELS: ReadonlySet<AtlasRel> = new Set(['uses', 'forbids']);

/** Labels on non-obvious lit edges (scoped interiors), set in proportional `t-note` clear of nodes. */
function EdgeLabels(edgeProps: EdgeLayerProps) {
  if (!edgeProps.highlighting) {
    return null;
  }
  const lit = drawnEdges(edgeProps).filter(
    (d) => d.lit && d.curve === undefined && !SELF_EVIDENT_RELS.has(d.edge.rel),
  );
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

const overlaps = (first: Box, second: Box) =>
  first.x < second.x + second.w &&
  second.x < first.x + first.w &&
  first.y < second.y + second.h &&
  second.y < first.y + first.h;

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

/** Converts an orthogonal polyline into a smooth SVG path with `radius` px rounded corners. */
function roundedOrthoPath(points: readonly Point[], radius = 6): string {
  const [first, second] = points;
  if (first === undefined) {
    return '';
  }
  if (points.length === 2 && second !== undefined) {
    return `M ${first.x} ${first.y} L ${second.x} ${second.y}`;
  }
  let path = `M ${first.x} ${first.y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const prev = points[i - 1];
    const curr = points[i];
    const next = points[i + 1];
    if (prev === undefined || curr === undefined || next === undefined) {
      continue;
    }
    const inLength = Math.hypot(curr.x - prev.x, curr.y - prev.y);
    const outLength = Math.hypot(next.x - curr.x, next.y - curr.y);
    const cornerRadius = Math.min(radius, inLength / 2, outLength / 2);
    if (cornerRadius < 0.5) {
      path += ` L ${curr.x} ${curr.y}`;
      continue;
    }
    const beforeX = curr.x - ((curr.x - prev.x) / inLength) * cornerRadius;
    const beforeY = curr.y - ((curr.y - prev.y) / inLength) * cornerRadius;
    const afterX = curr.x + ((next.x - curr.x) / outLength) * cornerRadius;
    const afterY = curr.y + ((next.y - curr.y) / outLength) * cornerRadius;
    path += ` L ${beforeX} ${beforeY} Q ${curr.x} ${curr.y} ${afterX} ${afterY}`;
  }
  const last = points.at(-1);
  if (last !== undefined) {
    path += ` L ${last.x} ${last.y}`;
  }
  return path;
}

const STROKE_CLASS = {
  ink: 'stroke-ink',
  inkMuted: 'stroke-ink/60',
  inkSoft: 'stroke-ink/40',
  rail: 'stroke-rail',
  railQuiet: 'stroke-rail/55',
  forbid: 'stroke-forbid',
  forbidQuiet: 'stroke-forbid/40',
};
const FILL_CLASS = {
  ink: 'fill-ink',
  inkMuted: 'fill-ink/60',
  inkSoft: 'fill-ink/40',
  rail: 'fill-rail',
  railQuiet: 'fill-rail/55',
  forbid: 'fill-forbid',
  forbidQuiet: 'fill-forbid/40',
};
type EdgePaint = keyof typeof STROKE_CLASS;

export function EdgeLine({
  points,
  curve,
  rel,
  paint,
  width = STROKE,
}: {
  points: readonly Point[];
  curve?: { start: Point; c1: Point; c2: Point; end: Point };
  rel: AtlasRel;
  paint: EdgePaint;
  width?: number;
}) {
  const [atSrc, atDst] = ENDS[rel];
  const hatched = rel === 'forbids';
  if (curve !== undefined) {
    const path = `M ${curve.start.x} ${curve.start.y} C ${curve.c1.x} ${curve.c1.y} ${curve.c2.x} ${curve.c2.y} ${curve.end.x} ${curve.end.y}`;
    return (
      <>
        <path
          d={path}
          className={clsx('fill-none', STROKE_CLASS[paint])}
          strokeWidth={hatched ? Math.max(1, width * 0.85) : width}
          strokeDasharray={hatched ? '4 3' : DASH[rel]}
          strokeLinecap={hatched ? 'butt' : 'round'}
        />
        {hatched && (
          <path
            d={path}
            className={clsx('fill-none', STROKE_CLASS[paint])}
            strokeWidth={Math.max(5.5, width * 4.5)}
            strokeDasharray="1.25 6.75"
            strokeLinecap="butt"
            opacity={0.75}
          />
        )}
        {atSrc !== undefined && (
          <End mark={atSrc} tip={curve.start} from={curve.c1} paint={paint} />
        )}
        {atDst !== undefined && <End mark={atDst} tip={curve.end} from={curve.c2} paint={paint} />}
      </>
    );
  }
  const first = points[0];
  const second = points[1];
  const last = points.at(-1);
  const before = points.at(-2);
  if (first === undefined || second === undefined || last === undefined || before === undefined) {
    return null;
  }
  const path = roundedOrthoPath(points, 6);
  return (
    <>
      <path
        d={path}
        className={clsx('fill-none', STROKE_CLASS[paint])}
        strokeWidth={hatched ? Math.max(1, width * 0.85) : width}
        strokeDasharray={hatched ? '4 3' : DASH[rel]}
        strokeLinecap={hatched ? 'butt' : 'round'}
        strokeLinejoin="round"
      />
      {hatched && (
        <path
          d={path}
          className={clsx('fill-none', STROKE_CLASS[paint])}
          strokeWidth={Math.max(5.5, width * 4.5)}
          strokeDasharray="1.25 6.75"
          strokeLinecap="butt"
          opacity={0.75}
        />
      )}
      {atSrc !== undefined && <End mark={atSrc} tip={first} from={second} paint={paint} />}
      {atDst !== undefined && <End mark={atDst} tip={last} from={before} paint={paint} />}
    </>
  );
}

/** An end glyph at `tip`, oriented along the segment arriving from `from`. */
function End({
  mark,
  tip,
  from,
  paint,
}: {
  mark: EndMark;
  tip: Point;
  from: Point;
  paint: EdgePaint;
}) {
  const len = Math.hypot(tip.x - from.x, tip.y - from.y) || 1;
  const ux = (tip.x - from.x) / len;
  const uy = (tip.y - from.y) / len;
  // Back along the segment by `back`, then across it by `across`.
  const at = (back: number, across: number) =>
    `${tip.x - ux * back - uy * across},${tip.y - uy * back + ux * across}`;
  const stroke = STROKE_CLASS[paint];
  switch (mark) {
    case 'arrow':
      return (
        <polygon
          points={`${at(0, 0)} ${at(7, 3.5)} ${at(7, -3.5)}`}
          className={FILL_CLASS[paint]}
        />
      );
    case 'triangle':
      return (
        <polygon
          points={`${at(0, 0)} ${at(8, 4.5)} ${at(8, -4.5)}`}
          className={clsx('fill-ground', stroke)}
          strokeWidth={STROKE}
        />
      );
    case 'square':
      return (
        <polygon
          points={`${at(0, 3)} ${at(6, 3)} ${at(6, -3)} ${at(0, -3)}`}
          className={clsx('fill-ground', stroke)}
          strokeWidth={STROKE}
        />
      );
    case 'socket':
      return (
        <polyline
          points={`${at(6, 4)} ${at(2, 4)} ${at(2, -4)} ${at(6, -4)}`}
          className={clsx('fill-none', stroke)}
          strokeWidth={STROKE}
        />
      );
    case 'prohibit': {
      // The prohibit sign at the end it may not reach: a ring on the line, slashed.
      const ringRadius = 4.5;
      const cx = tip.x - ux * (ringRadius + 1.5);
      const cy = tip.y - uy * (ringRadius + 1.5);
      const slashOffset = ringRadius * Math.SQRT1_2;
      return (
        <g className={stroke} strokeWidth={STROKE}>
          <circle cx={cx} cy={cy} r={ringRadius} className="fill-ground" />
          <line
            x1={cx - slashOffset}
            y1={cy + slashOffset}
            x2={cx + slashOffset}
            y2={cy - slashOffset}
          />
        </g>
      );
    }
  }
}

// ---------------------------------------------------------------- controls

function ZoomControls({
  onIn,
  onOut,
  onFit,
  onReset,
  zoom,
  place: placement,
}: {
  onIn: () => void;
  onOut: () => void;
  onFit: () => void;
  onReset: () => void;
  zoom: number;
  place: { top?: number; right?: number; bottom?: number | string; left?: number };
}) {
  const button =
    'touch-hit t-label flex h-7 min-w-7 items-center justify-center px-1.5 text-ink hover:bg-selection transition-transform duration-100 ease-out active:scale-[0.97] disabled:active:scale-100 focus-visible:outline-2 focus-visible:outline-accent disabled:text-tertiary pointer-coarse:h-9 pointer-coarse:min-w-9';
  return (
    <div
      role="toolbar"
      aria-label="Zoom"
      className="absolute flex items-center border border-resting bg-raised/95"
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
