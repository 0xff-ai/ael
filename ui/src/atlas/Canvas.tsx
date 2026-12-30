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
import {
  ArrowRightIcon,
  ArrowsInSimpleIcon,
  ArrowsOutSimpleIcon,
  CaretRightIcon,
  KeyIcon,
  MinusIcon,
  PlusIcon,
  ProhibitIcon,
  PushPinSimpleIcon,
  ShieldCheckIcon,
  ShieldWarningIcon,
} from '@phosphor-icons/react';
import { Link, useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { CSSProperties, KeyboardEvent, MouseEvent, PointerEvent, ReactNode } from 'react';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { match, P } from 'ts-pattern';
import type { Graph } from '../ael/graph';
import type { EntityKind, Layer } from '../ael/keys';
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
import type { Box, Point } from '../diagrams/geometry';
import { adjacentPairs, STROKE } from '../diagrams/geometry';
import type { AtlasGeometry, PlacedNode } from './elk';
import { elbow, FRAME_HEAD } from './elk';
import type { Highlight, NodeMarks, SpotClass, Spotlight, TrustMark } from './focus';
import { markWords, spotClass } from './focus';
import type { AtlasDrawing, Card } from './geometry';
import { nodeTitle, partsText } from './geometry';
import type { AtlasEdge, AtlasNode, AtlasRel } from './projection';
import type { Area, View } from './view';
import { clampK, DESKTOP_FIT_K, fitView, initialView, LEGIBLE_K, MAX_K, MIN_K } from './view';

interface CanvasProps {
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
  inset?: { top: number; right: number; bottom: number; left: number };
  /** Where the zoom controls sit: the top band's right end, or the bottom left (a phone). */
  controls?: 'top' | 'bottom';
}

const STEP_K = 1.25;
/** Pointer travel before a press becomes a pan (and its click is swallowed): a finger wobbles. */
const DRAG = { mouse: 4, touch: 10 };
/** Room kept around a node panned into view. */
const REVEAL = 24;
const NO_INSET = { top: 0, right: 0, bottom: 0, left: 0 };

/** `view` zoomed to `k` about the viewport point `at`. */
const zoomAt = (view: View, zoom: number, at: Point, smooth: boolean): View => {
  const next = clampK(zoom);
  const ratio = next / view.k;
  return {
    k: next,
    x: at.x - (at.x - view.x) * ratio,
    y: at.y - (at.y - view.y) * ratio,
    smooth,
  };
};

export function Canvas(props: CanvasProps) {
  const { geometry, projection } = props.drawing;
  const { onHover } = props;
  const inset = props.inset ?? NO_INSET;
  const viewport = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<{ w: number; h: number }>();
  const [view, setView] = useState<View>({ x: 0, y: 0, k: 1, smooth: false });

  useLayoutEffect(() => {
    const el = viewport.current;
    if (el === null) {
      return;
    }
    const read = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const area = (viewportSize: { w: number; h: number }): Area => ({
    x: inset.left,
    y: inset.top,
    w: Math.max(80, viewportSize.w - inset.left - inset.right),
    h: Math.max(80, viewportSize.h - inset.top - inset.bottom),
  });

  const openFloor = props.controls === 'bottom' ? LEGIBLE_K : DESKTOP_FIT_K;

  // The reader panned or zoomed since the drawing opened: a resize then keeps their view.
  const touched = useRef(false);
  // A new drawing (another level, a container opened) opens framed, and tracks viewport/toolbar
  // resizes until the reader pans or zooms it.
  const opened = useRef<{
    g: AtlasGeometry;
    w: number;
    h: number;
    top: number;
    right: number;
    bottom: number;
    left: number;
    floor: number;
  }>(null);
  useLayoutEffect(() => {
    if (size === undefined) {
      return;
    }
    const last = opened.current;
    const same = last !== null && last.g === geometry;
    const unchanged =
      same &&
      last.w === size.w &&
      last.h === size.h &&
      last.top === inset.top &&
      last.right === inset.right &&
      last.bottom === inset.bottom &&
      last.left === inset.left &&
      last.floor === openFloor;
    if (same && (touched.current || unchanged)) {
      return;
    }
    opened.current = {
      g: geometry,
      w: size.w,
      h: size.h,
      top: inset.top,
      right: inset.right,
      bottom: inset.bottom,
      left: inset.left,
      floor: openFloor,
    };
    touched.current = false;
    setView({
      ...initialView(
        geometry,
        {
          x: inset.left,
          y: inset.top,
          w: Math.max(80, size.w - inset.left - inset.right),
          h: Math.max(80, size.h - inset.top - inset.bottom),
        },
        openFloor,
      ),
      smooth: false,
    });
  }, [geometry, size, inset.top, inset.right, inset.bottom, inset.left, openFloor]);

  const centre = (): Point => ({ x: (size?.w ?? 0) / 2, y: (size?.h ?? 0) / 2 });
  const zoomBy = (factor: number) => {
    touched.current = true;
    setView((previousView) => zoomAt(previousView, previousView.k * factor, centre(), true));
  };

  // Wheel zooms about the cursor; it must cancel the page's scroll, so it is not passive.
  useEffect(() => {
    const el = viewport.current;
    if (el === null) {
      return;
    }
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = el.getBoundingClientRect();
      const unit = event.deltaMode === 1 ? 16 : 1;
      // A trackpad pinch arrives as a ctrl-wheel with small deltas.
      const rate = event.ctrlKey ? 0.01 : 0.0015;
      const factor = Math.exp(-event.deltaY * unit * rate);
      touched.current = true;
      setView((previousView) =>
        zoomAt(
          previousView,
          previousView.k * factor,
          { x: event.clientX - rect.left, y: event.clientY - rect.top },
          false,
        ),
      );
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  // One pointer pans once it travels past DRAG; two pinch about their midpoint.
  const pointers = useRef(new Map<number, Point>());
  const gesture = useRef<{
    from: View;
    start: Point;
    span: number;
    moved: boolean;
    slop: number;
  }>(null);
  const swallowClick = useRef(false);
  // Where the press behind the next click began: a node's key, one of a node's own buttons
  // (null), or the background (undefined). Focus pans a node into view during the press, so its
  // release can land beside it, and the click then reaches the viewport rather than the node.
  const pressedOn = useRef<string | null | undefined>(undefined);
  const local = (event: PointerEvent): Point => {
    const rect = viewport.current?.getBoundingClientRect();
    return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) };
  };
  const midpoint = (): { at: Point; span: number } => {
    const points = [...pointers.current.values()];
    const first = points[0] ?? { x: 0, y: 0 };
    const second = points[1] ?? first;
    return {
      at: { x: (first.x + second.x) / 2, y: (first.y + second.y) / 2 },
      span: Math.hypot(first.x - second.x, first.y - second.y),
    };
  };
  const begin = (pointerType: string) => {
    const { at, span } = midpoint();
    gesture.current = {
      from: view,
      start: at,
      span,
      moved: gesture.current?.moved ?? false,
      slop: pointerType === 'mouse' ? DRAG.mouse : DRAG.touch,
    };
  };
  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.pointerType === 'mouse' && event.button !== 0) {
      return;
    }
    const target = event.target instanceof Element ? event.target : null;
    pressedOn.current =
      target?.closest('[data-atlas-node]') == null
        ? undefined
        : (target.closest<HTMLElement>('[data-atlas-key]')?.dataset.atlasKey ?? null);
    pointers.current.set(event.pointerId, local(event));
    swallowClick.current = false;
    begin(event.pointerType);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!pointers.current.has(event.pointerId)) {
      return;
    }
    pointers.current.set(event.pointerId, local(event));
    const activeGesture = gesture.current;
    if (activeGesture === null) {
      return;
    }
    const { at, span } = midpoint();
    if (!activeGesture.moved) {
      if (
        Math.hypot(at.x - activeGesture.start.x, at.y - activeGesture.start.y) <
          activeGesture.slop &&
        pointers.current.size < 2
      ) {
        return;
      }
      activeGesture.moved = true;
      touched.current = true;
      viewport.current?.setPointerCapture(event.pointerId);
    }
    const zoom =
      pointers.current.size > 1 && activeGesture.span > 0
        ? activeGesture.from.k * (span / activeGesture.span)
        : activeGesture.from.k;
    const zoomed = zoomAt(activeGesture.from, zoom, activeGesture.start, false);
    setView({
      ...zoomed,
      x: zoomed.x + at.x - activeGesture.start.x,
      y: zoomed.y + at.y - activeGesture.start.y,
    });
  };
  const onPointerEnd = (event: PointerEvent<HTMLDivElement>) => {
    if (!pointers.current.delete(event.pointerId)) {
      return;
    }
    if (gesture.current?.moved === true) {
      swallowClick.current = true;
    }
    if (pointers.current.size === 0) {
      gesture.current = null;
    } else {
      begin(event.pointerType);
    }
  };
  const onClickCapture = (event: MouseEvent) => {
    if (!swallowClick.current) {
      return;
    }
    swallowClick.current = false;
    event.preventDefault();
    event.stopPropagation();
  };

  /** Pans just enough to show `box` (drawing coordinates) clear of the floating chrome. */
  const reveal = useCallback(
    (box: Box) => {
      if (size === undefined) {
        return;
      }
      const lo = { x: inset.left + REVEAL, y: inset.top + REVEAL };
      const hi = { x: size.w - inset.right - REVEAL, y: size.h - inset.bottom - REVEAL };
      setView((previousView) => {
        const left = previousView.x + box.x * previousView.k;
        const top = previousView.y + box.y * previousView.k;
        const right = left + box.w * previousView.k;
        const bottom = top + box.h * previousView.k;
        let dx = 0;
        let dy = 0;
        if (left < lo.x) {
          dx = lo.x - left;
        } else if (right > hi.x) {
          dx = Math.max(hi.x - right, lo.x - left);
        }
        if (top < lo.y) {
          dy = lo.y - top;
        } else if (bottom > hi.y) {
          dy = Math.max(hi.y - bottom, lo.y - top);
        }
        return dx === 0 && dy === 0
          ? previousView
          : { ...previousView, x: previousView.x + dx, y: previousView.y + dy, smooth: true };
      });
    },
    [size, inset.left, inset.top, inset.right, inset.bottom],
  );

  const placed = useMemo(() => new Map(geometry.nodes.map((n) => [n.key, n])), [geometry]);
  // The selected node stays in view, also when its card narrows the clear area.
  const selectedBox = props.selected === undefined ? undefined : placed.get(props.selected);
  useEffect(() => {
    if (selectedBox !== undefined) {
      reveal(clickBox(selectedBox));
    }
  }, [selectedBox, reveal]);
  const atlasNodes = useMemo(() => {
    const out = new Map<string, AtlasNode>();
    const walk = (node: AtlasNode) => {
      out.set(node.key, node);
      node.members.forEach(walk);
    };
    projection.nodes.forEach(walk);
    return out;
  }, [projection]);

  /** Arrow keys: the nearest node whose centre lies that way, favouring the straight line. */
  const onNodeKey = (from: string) => (event: KeyboardEvent) => {
    const dir = ARROWS[event.key];
    if (dir === undefined) {
      return;
    }
    const fromPlaced = placed.get(from);
    if (fromPlaced === undefined) {
      return;
    }
    const fromCentre = centreOf(clickBox(fromPlaced));
    let best: { key: string; score: number } | undefined;
    for (const placedNode of geometry.nodes) {
      if (placedNode.key === from) {
        continue;
      }
      const candidateCentre = centreOf(clickBox(placedNode));
      const along =
        (candidateCentre.x - fromCentre.x) * dir.x + (candidateCentre.y - fromCentre.y) * dir.y;
      if (along <= 1) {
        continue;
      }
      const across = Math.abs(
        (candidateCentre.x - fromCentre.x) * dir.y - (candidateCentre.y - fromCentre.y) * dir.x,
      );
      const score = along + across * 2;
      if (best === undefined || score < best.score) {
        best = { key: placedNode.key, score };
      }
    }
    if (best === undefined) {
      return;
    }
    event.preventDefault();
    const el = viewport.current?.querySelector<HTMLElement>(
      `[data-atlas-key="${CSS.escape(best.key)}"]`,
    );
    el?.focus({ preventScroll: true });
  };

  const highlighting = props.highlight.keys.size > 0;
  const [hovered, setHovered] = useState<string>();
  const handleHover = (key: string | undefined) => {
    setHovered(key);
    onHover(key);
  };
  const anchor = hovered ?? props.selected;
  const { forbidsByNode, litKeys } = useMemo(() => {
    const forbids = new Map<string, ForbidRole>();
    if (!highlighting) {
      return { forbidsByNode: forbids, litKeys: props.highlight.keys };
    }
    if (anchor === undefined || props.fixed === true) {
      for (const edge of projection.edges) {
        if (edge.rel === 'forbids' && props.highlight.edges.has(edge.id)) {
          forbids.set(edge.dst, 'forbidden');
        }
      }
      return { forbidsByNode: forbids, litKeys: props.highlight.keys };
    }
    const usedByAnchor = new Set<string>();
    const activeKeys = new Set<string>([anchor]);
    for (const edge of projection.edges) {
      if (!props.highlight.edges.has(edge.id)) {
        continue;
      }
      if (edge.rel === 'forbids') {
        if (edge.src === anchor) {
          activeKeys.add(edge.dst);
        }
      } else {
        activeKeys.add(edge.src);
        activeKeys.add(edge.dst);
        if (edge.src === anchor) {
          usedByAnchor.add(edge.dst);
        }
      }
    }
    for (const edge of projection.edges) {
      if (edge.rel !== 'forbids' || !props.highlight.edges.has(edge.id)) {
        continue;
      }
      if (edge.src !== anchor) {
        continue;
      }
      // If `anchor` actively uses this container and forbids a collapsed child inside it,
      // mark it as `partial` so it stays a normal used card instead of contradicting its arrow.
      forbids.set(edge.dst, usedByAnchor.has(edge.dst) ? 'partial' : 'forbidden');
    }
    return { forbidsByNode: forbids, litKeys: activeKeys };
  }, [
    highlighting,
    projection.edges,
    props.highlight.edges,
    props.highlight.keys,
    props.fixed,
    anchor,
  ]);
  const surfaces = useMemo(
    () => containerSurfaces(geometry.nodes, atlasNodes),
    [geometry.nodes, atlasNodes],
  );
  const frameTitle =
    projection.level.kind === 'scope'
      ? nodeTitle(props.graph, projection.level.component)
      : undefined;

  return (
    <div className="relative h-full w-full">
      <section
        ref={viewport}
        aria-label={props.label}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerEnd}
        onPointerCancel={onPointerEnd}
        onClickCapture={onClickCapture}
        // A click on the background, or Esc, lets the selection go. A press that began on a node
        // clicks that node, wherever the release lands.
        onClick={(event) => {
          const from = pressedOn.current;
          pressedOn.current = undefined;
          if (
            event.target instanceof Element &&
            event.target.closest('[data-atlas-node]') !== null
          ) {
            return;
          }
          if (from === undefined) {
            props.onSelect(undefined);
          } else if (from !== null) {
            viewport.current
              ?.querySelector<HTMLElement>(`[data-atlas-key="${CSS.escape(from)}"]`)
              ?.click();
          }
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            props.onSelect(undefined);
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
          {geometry.nodes.map((placedNode) => {
            const surface = surfaces.get(placedNode.key);
            if (placedNode.label === undefined || surface === undefined) {
              return null;
            }
            // The frame starts on its title's centre line: the title is notched into its top edge.
            const line = placedNode.label.h / 2;
            return (
              <div
                key={placedNode.key}
                aria-hidden
                className={clsx(
                  'pointer-events-none absolute border',
                  LAYER_BORDER[layerOfNode(atlasNodes, placedNode.key)],
                  frameDim(props, placedNode.key, highlighting),
                )}
                style={{
                  ...place({
                    ...placedNode.box,
                    y: placedNode.box.y + line,
                    h: placedNode.box.h - line,
                  }),
                  backgroundColor: `var(${surface.body})`,
                }}
              />
            );
          })}
          <Edges
            {...props}
            placed={placed}
            highlighting={highlighting}
            anchor={props.fixed === true ? undefined : anchor}
          />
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
          {geometry.nodes.map((placedNode) => {
            const node = atlasNodes.get(placedNode.key);
            const card = props.drawing.cards.get(placedNode.key);
            if (node === undefined || card === undefined) {
              return null;
            }
            return (
              <NodeView
                key={placedNode.key}
                placed={placedNode}
                surface={surfaces.get(placedNode.key)}
                node={node}
                card={card}
                canvas={props}
                highlighting={highlighting}
                litKeys={litKeys}
                forbidRole={forbidsByNode.get(placedNode.key)}
                onHover={handleHover}
                onKeyDown={onNodeKey(placedNode.key)}
                onFocus={() => reveal(clickBox(placedNode))}
              />
            );
          })}
          <EdgeLabels
            {...props}
            placed={placed}
            highlighting={highlighting}
            anchor={props.fixed === true ? undefined : anchor}
          />
        </div>
      </section>
      <ZoomControls
        onIn={() => zoomBy(STEP_K)}
        onOut={() => zoomBy(1 / STEP_K)}
        onFit={() => {
          touched.current = true;
          if (size !== undefined) {
            setView(fitView(geometry, area(size)));
          }
        }}
        onReset={() => {
          touched.current = false;
          if (size !== undefined) {
            setView(initialView(geometry, area(size), openFloor));
          }
        }}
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

const ARROWS: Record<string, Point> = {
  ArrowRight: { x: 1, y: 0 },
  ArrowLeft: { x: -1, y: 0 },
  ArrowDown: { x: 0, y: 1 },
  ArrowUp: { x: 0, y: -1 },
};

const centreOf = (box: Box): Point => ({ x: box.x + box.w / 2, y: box.y + box.h / 2 });

/** What a node's link covers: an open container's header, else its card. */
const clickBox = (placedNode: PlacedNode): Box => placedNode.label ?? placedNode.box;

const place = (box: Box) => ({ left: box.x, top: box.y, width: box.w, height: box.h });

const LAYER_BORDER: Record<Layer, string> = {
  intent: 'border-layer-intent',
  architecture: 'border-layer-architecture',
  behavior: 'border-layer-behavior',
  reasoning: 'border-layer-reasoning',
};

/**
 * An open container is drawn as a boundary on a technical drawing: one hairline frame in its
 * facet's colour, a recessed plate inside it, and its title and controls notched into the top edge,
 * so the chrome weighs less than the cards it holds. Nested plates alternate with ground by depth:
 * every level is one step from the level around it, however deep the nesting goes.
 */
interface Surface {
  /** The container's body. */
  body: string;
  /** What lies around it: the canvas, or its parent's body. */
  outer: string;
}

const PLATE: Record<Layer, string> = {
  intent: '--ael-plate-intent',
  architecture: '--ael-plate-architecture',
  behavior: '--ael-plate-behavior',
  reasoning: '--ael-plate-reasoning',
};

/** Each open container's surfaces; containers come before their members. */
function containerSurfaces(
  nodes: readonly PlacedNode[],
  atlas: ReadonlyMap<string, AtlasNode>,
): Map<string, Surface> {
  const out = new Map<string, Surface>();
  const depth = new Map<string, number>();
  for (const placedNode of nodes) {
    const nodeDepth = placedNode.parent === undefined ? 0 : (depth.get(placedNode.parent) ?? 0) + 1;
    depth.set(placedNode.key, nodeDepth);
    if (placedNode.label === undefined) {
      continue;
    }
    const outer =
      (placedNode.parent === undefined ? undefined : out.get(placedNode.parent)?.body) ??
      '--ael-ground';
    const body = nodeDepth % 2 === 0 ? PLATE[layerOfNode(atlas, placedNode.key)] : '--ael-ground';
    out.set(placedNode.key, { body, outer });
  }
  return out;
}

const layerOfNode = (nodes: ReadonlyMap<string, AtlasNode>, key: string): Layer =>
  layerOf(nodes.get(key)?.entity.kind ?? 'component');

type ForbidRole = 'forbidden' | 'partial';

/** The label word of a card that is forbidden, or that contains a forbidden component. */
const FORBID_WORD: Record<ForbidRole, string> = {
  forbidden: 'forbidden',
  partial: 'contains forbidden component',
};

const outOfSpot = (canvasProps: CanvasProps, key: string) =>
  canvasProps.spotlight !== undefined && spotClass(canvasProps.spotlight, key) === 'out';

/** Faded softly: outside the focus while something is focused, or outside the spotlight. */
function dim(
  canvasProps: CanvasProps,
  key: string,
  highlighting: boolean,
  litKeys: ReadonlySet<string>,
): string {
  const outOfFocus = highlighting && !litKeys.has(key);
  return clsx((outOfFocus || outOfSpot(canvasProps, key)) && 'opacity-20');
}

/** An open container's frame keeps its members' context: it fades less. */
function frameDim(canvasProps: CanvasProps, key: string, highlighting: boolean): string {
  const outOfFocus = highlighting && !canvasProps.highlight.keys.has(key);
  return clsx((outOfFocus || outOfSpot(canvasProps, key)) && 'opacity-35');
}

// ---------------------------------------------------------------- nodes

const SPOT_FILL: Record<SpotClass, string> = {
  root: 'bg-invert text-on-invert',
  kept: 'bg-yellow text-bar',
  related: 'bg-ground text-secondary',
  out: 'bg-ground text-ink',
};

/** A card's icon tint per spotlight class; the classes not listed keep the default tint. */
const ICON_TONE: Partial<Record<SpotClass, string>> = {
  root: 'text-on-invert',
  kept: 'text-bar',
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

/** A card's border class. A forbidden card, a stub, and a related card in a spotlight are dashed. */
function cardBorder(
  kind: EntityKind,
  forbidden: boolean,
  stub: boolean | undefined,
  spot: SpotClass | undefined,
): string {
  return match({ forbidden, stub, spot })
    .with({ forbidden: true }, () => 'border-dashed border-forbid')
    .with({ stub: true }, () => 'border-dashed border-rail')
    .with({ spot: 'related' }, () => `border-dashed ${LAYER_BORDER[layerOf(kind)]}`)
    .otherwise(() => LAYER_BORDER[layerOf(kind)]);
}

/** A card's fill class: its spotlight class, else the forbidden, stub, or plain fill. */
function cardFill(
  spot: SpotClass | undefined,
  forbidden: boolean,
  stub: boolean | undefined,
): string {
  return match({ spot, forbidden, stub })
    .with({ spot: P.string }, (card) => SPOT_FILL[card.spot])
    .with({ forbidden: true }, () => 'bg-forbid-tint text-ink')
    .with({ stub: true }, () => 'bg-ground text-secondary')
    .otherwise(() => 'bg-ground text-ink');
}

/** A card's `data-lit` state: absent while nothing is highlighted, else lit or faded. */
function litState(highlighting: boolean, lit: boolean): 'lit' | 'faded' | undefined {
  if (!highlighting) {
    return undefined;
  }
  return lit ? 'lit' : 'faded';
}

function NodeView({
  placed,
  surface,
  node,
  card,
  canvas: canvasProps,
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
  onKeyDown: (e: KeyboardEvent) => void;
  onFocus: () => void;
}) {
  const { ws } = useScope();
  const navigate = useNavigate();
  const { key } = node;
  const kind: EntityKind = node.entity.kind;
  const title = card.lines.join(' ');
  const container = placed.label !== undefined;
  const box = clickBox(placed);
  const spot =
    canvasProps.spotlight === undefined ? undefined : spotClass(canvasProps.spotlight, key);
  const marks = canvasProps.marks.get(key);
  const trust = canvasProps.trust?.glyphs.get(key) ?? [];
  const steps = canvasProps.steps ? canvasProps.highlight.steps.get(key) : undefined;
  const essential = canvasProps.spotlight?.essential.has(key) ?? false;
  const selected = canvasProps.selected === key;
  const lit = highlighting && litKeys.has(key);
  const forbidden = forbidRole === 'forbidden';
  const inverse = spot === 'root' || spot === 'kept';

  const faded = dim(canvasProps, key, highlighting, litKeys);
  // An open container's notches: its title and its controls, cut into the frame's top edge. Each
  // shows the surface outside above the edge and the body below it, unless Spotlight fills it.
  // A notch stays opaque when the container fades, so no edge shows through its title: its body
  // half takes the faded frame's colour, and only its ink fades.
  const filled = spot !== undefined && spot !== 'out';
  const notchFill = filled ? SPOT_FILL[spot] : 'bg-(image:--notch) text-ink';
  const notchInk = faded !== '' && '*:opacity-20';
  const notch = surface !== undefined && clsx(notchFill, notchInk);
  const below =
    surface === undefined || frameDim(canvasProps, key, highlighting) === ''
      ? `var(${surface?.body})`
      : `color-mix(in oklab, var(${surface.body}) 35%, var(${surface.outer}))`;
  const notchStyle =
    surface === undefined || filled
      ? undefined
      : ({
          '--notch': `linear-gradient(var(${surface.outer}) 50%, ${below} 50%)`,
        } as CSSProperties);
  const border = !container && cardBorder(kind, forbidden, node.stub, spot);
  const fill = !container && cardFill(spot, forbidden, node.stub);
  const iconTone = spot === undefined ? undefined : ICON_TONE[spot];

  const words = [
    card.owner === undefined ? title : `${card.owner} / ${title}`,
    kind,
    node.stub ? 'outside' : undefined,
    node.parts === undefined ? undefined : partsText(node.parts),
    forbidRole === undefined ? undefined : FORBID_WORD[forbidRole],
    spot === undefined ? undefined : SPOT_WORD[spot],
    essential ? 'essential' : undefined,
    ...markWords(marks),
    ...trust,
    steps === undefined ? undefined : `step ${steps.join(', ')}`,
  ].filter((w) => w !== undefined);

  const onClick = (event: MouseEvent<HTMLAnchorElement>) => {
    if (canvasProps.onPick !== undefined) {
      event.preventDefault();
      canvasProps.onPick(key);
      return;
    }
    if (!(event.metaKey || event.ctrlKey)) {
      canvasProps.onSelect(key);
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

  const button = clsx(
    'touch-hit flex w-7 shrink-0 items-center justify-center',
    container
      ? 'hover:bg-selection'
      : clsx('border-l-[1.5px]', LAYER_BORDER[layerOf(kind)], 'hover:bg-selection'),
    'focus-visible:outline-2 focus-visible:outline-accent',
  );
  const textTone = clsx(!inverse && 'text-secondary');
  const face = (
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
  const decor = (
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
      {!forbidden && (
        <Corner
          marks={marks}
          trust={trust}
          place={container ? 'right-[4.5rem] bg-(image:--notch)' : undefined}
        />
      )}
    </>
  );
  const controls = (
    <>
      {(node.parts !== undefined || node.open === true) && (
        <button
          type="button"
          aria-label={node.open === true ? `Collapse ${title}` : `Expand ${title}`}
          title={node.open === true ? `Collapse ${title}` : `Expand ${title}`}
          aria-expanded={node.open === true}
          onClick={() => canvasProps.onToggle(key, node.open !== true)}
          className={button}
        >
          {node.open === true ? (
            <ArrowsInSimpleIcon size={14} aria-hidden />
          ) : (
            <ArrowsOutSimpleIcon size={14} aria-hidden />
          )}
        </button>
      )}
      {node.open === true && node.interior && (
        <button
          type="button"
          aria-label={`Inside ${title}`}
          title={`Inside ${title}`}
          onClick={() => canvasProps.onDrill(key)}
          className={button}
        >
          <CaretRightIcon size={14} aria-hidden />
        </button>
      )}
    </>
  );
  return (
    <div
      className={clsx(
        'absolute flex items-stretch',
        !container && 'border-[1.5px]',
        border,
        fill,
        !container && faded,
        selected && !container && 'outline-[1.5px] outline-accent outline-offset-[3px]',
      )}
      style={container ? { ...place(box), ...notchStyle } : place(box)}
      data-atlas-node
      data-lit={litState(highlighting, lit)}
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
      {essential && (
        <span
          aria-hidden
          className="pointer-events-none absolute -inset-[5px] border-[1.5px] border-ink"
          style={container ? { bottom: box.h - placed.box.h - 5 } : undefined}
        />
      )}
      {selected && container && (
        // Around the whole container, its notched title included.
        <span
          aria-hidden
          className="pointer-events-none absolute inset-0 outline-[1.5px] outline-accent outline-offset-[3px]"
          style={{ bottom: box.h - placed.box.h }}
        />
      )}
      {forbidden && !container && (
        <span
          aria-hidden
          className="pointer-events-none absolute -top-2 -right-2 z-10 flex size-[18px] items-center justify-center border border-forbid bg-forbid-tint text-forbid"
        >
          <ProhibitIcon size={11} weight="bold" aria-hidden />
        </span>
      )}
      {container ? (
        // An open container's tags hang on its frame's top edge, not on its title's box, and fade
        // with it.
        <span
          aria-hidden
          className={clsx('pointer-events-none absolute inset-x-0 bottom-0', faded)}
          style={{ top: box.h / 2 }}
        >
          {decor}
        </span>
      ) : (
        decor
      )}
      <Link
        to="/w/$ws"
        params={{ ws }}
        search={(prev: unknown) => ({
          ...atMap(prev as ShellSearch, key),
          spec: undefined,
        })}
        resetScroll={false}
        onClick={onClick}
        onFocus={() => {
          onFocus();
          onHover(key);
        }}
        onBlur={() => onHover(undefined)}
        onKeyDown={onKeyDown}
        // A card drills into its interior on a double click (the map card has the button).
        onDoubleClick={(event) => {
          if (!node.interior || canvasProps.onPick !== undefined) {
            return;
          }
          event.preventDefault();
          canvasProps.onDrill(key);
        }}
        draggable={false}
        data-atlas-key={key}
        aria-current={selected ? 'true' : undefined}
        aria-label={words.join(', ')}
        title={title}
        className={clsx(
          'flex min-w-0 flex-1 outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent',
          container ? 'items-center pl-2' : 'items-start gap-1.5 px-2.5 py-[3.5px]',
        )}
      >
        {container ? (
          <span className={clsx('flex h-5 min-w-0 items-center gap-1.5 px-1.5', notch)}>
            {face}
          </span>
        ) : (
          face
        )}
      </Link>
      {container ? (
        <span className={clsx('mr-2 flex h-5 self-center', notch)}>{controls}</span>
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
