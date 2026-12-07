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
  LockSimpleIcon,
  MinusIcon,
  PlusIcon,
  ProhibitIcon,
  ShieldCheckIcon,
  ShieldWarningIcon,
} from '@phosphor-icons/react';
import { Link, useNavigate } from '@tanstack/react-router';
import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { Graph } from '../ael/graph';
import { type EntityKind, type Layer, layerOf } from '../ael/keys';
import { atMap, carried, shellSearch } from '../ael/search';
import { DIFF_LETTER } from '../app/marks';
import { HazardSwatch, KindIcon, useScope } from '../atoms';
import type { Box, Point } from '../diagrams/geometry';
import { STROKE } from '../diagrams/geometry';
import { type AtlasGeometry, elbow, FRAME_HEAD, type PlacedNode } from './elk';
import type { Highlight, NodeMarks, SpotClass, Spotlight, TrustMark } from './focus';
import { markWords, spotClass } from './focus';
import { type AtlasDrawing, type Card, nodeTitle, partsText } from './geometry';
import type { AtlasEdge, AtlasNode, AtlasRel } from './projection';
import { type Area, clampK, fitView, initialView, MAX_K, MIN_K, type View } from './view';

interface CanvasProps {
  graph: Graph;
  drawing: AtlasDrawing;
  /** The edges drawn at rest (the overlays'); a lit node's own edges show besides. */
  edges: readonly AtlasEdge[];
  highlight: Highlight;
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
const zoomAt = (view: View, k: number, at: Point, smooth: boolean): View => {
  const next = clampK(k);
  const r = next / view.k;
  return { k: next, x: at.x - (at.x - view.x) * r, y: at.y - (at.y - view.y) * r, smooth };
};

export function Canvas(props: CanvasProps) {
  const { geometry: g, projection } = props.drawing;
  const inset = props.inset ?? NO_INSET;
  const viewport = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<{ w: number; h: number }>();
  const [view, setView] = useState<View>({ x: 0, y: 0, k: 1, smooth: false });
  const viewRef = useRef(view);
  viewRef.current = view;

  useLayoutEffect(() => {
    const el = viewport.current;
    if (el === null) return;
    const read = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const area = (s: { w: number; h: number }): Area => ({
    x: inset.left,
    y: inset.top,
    w: Math.max(80, s.w - inset.left - inset.right),
    h: Math.max(80, s.h - inset.top - inset.bottom),
  });

  // The reader panned or zoomed since the drawing opened: a resize then keeps their view.
  const touched = useRef(false);
  // A new drawing (another level, a container opened) opens legibly, and stays so through
  // resizes until the reader moves it.
  const opened = useRef<{ g: AtlasGeometry; w: number; h: number }>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the inset is read when a drawing opens
  useLayoutEffect(() => {
    if (size === undefined) return;
    const last = opened.current;
    const same = last !== null && last.g === g;
    if (same && (touched.current || (last.w === size.w && last.h === size.h))) return;
    opened.current = { g, w: size.w, h: size.h };
    touched.current = false;
    setView({ ...initialView(g, area(size)), smooth: false });
  }, [g, size]);

  const centre = (): Point => ({ x: (size?.w ?? 0) / 2, y: (size?.h ?? 0) / 2 });
  const zoomBy = (factor: number) => {
    touched.current = true;
    setView((v) => zoomAt(v, v.k * factor, centre(), true));
  };

  // Wheel zooms about the cursor; it must cancel the page's scroll, so it is not passive.
  useEffect(() => {
    const el = viewport.current;
    if (el === null) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const unit = e.deltaMode === 1 ? 16 : 1;
      // A trackpad pinch arrives as a ctrl-wheel with small deltas.
      const rate = e.ctrlKey ? 0.01 : 0.0015;
      const factor = Math.exp(-e.deltaY * unit * rate);
      touched.current = true;
      setView((v) =>
        zoomAt(v, v.k * factor, { x: e.clientX - rect.left, y: e.clientY - rect.top }, false),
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
  const local = (e: PointerEvent): Point => {
    const rect = viewport.current?.getBoundingClientRect();
    return { x: e.clientX - (rect?.left ?? 0), y: e.clientY - (rect?.top ?? 0) };
  };
  const midpoint = (): { at: Point; span: number } => {
    const ps = [...pointers.current.values()];
    const a = ps[0] ?? { x: 0, y: 0 };
    const b = ps[1] ?? a;
    return {
      at: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      span: Math.hypot(a.x - b.x, a.y - b.y),
    };
  };
  const begin = (pointerType: string) => {
    const { at, span } = midpoint();
    gesture.current = {
      from: viewRef.current,
      start: at,
      span,
      moved: gesture.current?.moved ?? false,
      slop: pointerType === 'mouse' ? DRAG.mouse : DRAG.touch,
    };
  };
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    const target = e.target instanceof Element ? e.target : null;
    pressedOn.current =
      target?.closest('[data-atlas-node]') == null
        ? undefined
        : (target.closest<HTMLElement>('[data-atlas-key]')?.dataset.atlasKey ?? null);
    pointers.current.set(e.pointerId, local(e));
    swallowClick.current = false;
    begin(e.pointerType);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!pointers.current.has(e.pointerId)) return;
    pointers.current.set(e.pointerId, local(e));
    const s = gesture.current;
    if (s === null) return;
    const { at, span } = midpoint();
    if (!s.moved) {
      if (Math.hypot(at.x - s.start.x, at.y - s.start.y) < s.slop && pointers.current.size < 2) {
        return;
      }
      s.moved = true;
      touched.current = true;
      viewport.current?.setPointerCapture(e.pointerId);
    }
    const k = pointers.current.size > 1 && s.span > 0 ? s.from.k * (span / s.span) : s.from.k;
    const zoomed = zoomAt(s.from, k, s.start, false);
    setView({ ...zoomed, x: zoomed.x + at.x - s.start.x, y: zoomed.y + at.y - s.start.y });
  };
  const onPointerEnd = (e: PointerEvent<HTMLDivElement>) => {
    if (!pointers.current.delete(e.pointerId)) return;
    if (gesture.current?.moved === true) swallowClick.current = true;
    if (pointers.current.size === 0) gesture.current = null;
    else begin(e.pointerType);
  };
  const onClickCapture = (e: MouseEvent) => {
    if (!swallowClick.current) return;
    swallowClick.current = false;
    e.preventDefault();
    e.stopPropagation();
  };

  /** Pans just enough to show `box` (drawing coordinates) clear of the floating chrome. */
  const reveal = useCallback(
    (box: Box) => {
      if (size === undefined) return;
      const lo = { x: inset.left + REVEAL, y: inset.top + REVEAL };
      const hi = { x: size.w - inset.right - REVEAL, y: size.h - inset.bottom - REVEAL };
      setView((v) => {
        const left = v.x + box.x * v.k;
        const top = v.y + box.y * v.k;
        const right = left + box.w * v.k;
        const bottom = top + box.h * v.k;
        let dx = 0;
        let dy = 0;
        if (left < lo.x) dx = lo.x - left;
        else if (right > hi.x) dx = Math.max(hi.x - right, lo.x - left);
        if (top < lo.y) dy = lo.y - top;
        else if (bottom > hi.y) dy = Math.max(hi.y - bottom, lo.y - top);
        return dx === 0 && dy === 0 ? v : { ...v, x: v.x + dx, y: v.y + dy, smooth: true };
      });
    },
    [size, inset.left, inset.top, inset.right, inset.bottom],
  );

  const placed = useMemo(() => new Map(g.nodes.map((n) => [n.key, n])), [g]);
  // The selected node stays in view, also when its card narrows the clear area.
  const selectedBox = props.selected === undefined ? undefined : placed.get(props.selected);
  useEffect(() => {
    if (selectedBox !== undefined) reveal(clickBox(selectedBox));
  }, [selectedBox, reveal]);
  const atlasNodes = useMemo(() => {
    const out = new Map<string, AtlasNode>();
    const walk = (n: AtlasNode) => {
      out.set(n.key, n);
      n.members.forEach(walk);
    };
    projection.nodes.forEach(walk);
    return out;
  }, [projection]);

  /** Arrow keys: the nearest node whose centre lies that way, favouring the straight line. */
  const onNodeKey = (from: string) => (e: KeyboardEvent) => {
    const dir = ARROWS[e.key];
    if (dir === undefined) return;
    const a = placed.get(from);
    if (a === undefined) return;
    const ca = centreOf(clickBox(a));
    let best: { key: string; score: number } | undefined;
    for (const n of g.nodes) {
      if (n.key === from) continue;
      const cb = centreOf(clickBox(n));
      const along = (cb.x - ca.x) * dir.x + (cb.y - ca.y) * dir.y;
      if (along <= 1) continue;
      const across = Math.abs((cb.x - ca.x) * dir.y - (cb.y - ca.y) * dir.x);
      const score = along + across * 2;
      if (best === undefined || score < best.score) best = { key: n.key, score };
    }
    if (best === undefined) return;
    e.preventDefault();
    const el = viewport.current?.querySelector<HTMLElement>(
      `[data-atlas-key="${CSS.escape(best.key)}"]`,
    );
    el?.focus({ preventScroll: true });
  };

  const highlighting = props.highlight.keys.size > 0;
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
        onClick={(e) => {
          const from = pressedOn.current;
          pressedOn.current = undefined;
          if (e.target instanceof Element && e.target.closest('[data-atlas-node]') !== null) return;
          if (from === undefined) props.onSelect(undefined);
          else if (from !== null) {
            viewport.current
              ?.querySelector<HTMLElement>(`[data-atlas-key="${CSS.escape(from)}"]`)
              ?.click();
          }
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') props.onSelect(undefined);
        }}
        className={`relative h-full w-full touch-none select-none overflow-clip ${props.onPick === undefined ? 'cursor-grab active:cursor-grabbing' : 'cursor-crosshair outline-[1.5px] outline-accent outline-dashed -outline-offset-4'}`}
      >
        <div
          data-atlas-view
          data-scale={view.k.toFixed(3)}
          className={`absolute top-0 left-0 origin-top-left ${view.smooth ? 'motion-safe:transition-transform motion-safe:duration-200 motion-safe:ease-out' : ''}`}
          style={{
            width: g.width,
            height: g.height,
            transform: `translate(${view.x}px, ${view.y}px) scale(${view.k})`,
          }}
        >
          {g.frame !== undefined && (
            <div
              aria-hidden
              className="pointer-events-none absolute border-[1.5px] border-ink"
              style={place(g.frame)}
            />
          )}
          {g.nodes
            .filter((n) => n.label !== undefined)
            .map((n) => (
              <div
                key={n.key}
                aria-hidden
                className={`pointer-events-none absolute border-[1.5px] bg-ground/60 ${LAYER_BORDER[layerOfNode(atlasNodes, n.key)]} ${frameDim(props, n.key, highlighting)}`}
                style={place(n.box)}
              />
            ))}
          <Edges {...props} placed={placed} highlighting={highlighting} />
          {g.frame !== undefined && frameTitle !== undefined && (
            // Over the edges: those entering from above pass under the title.
            <span
              aria-hidden
              className={`pointer-events-none absolute bg-ground px-1 ${frameTitle.mono ? 't-mono' : 't-strong'}`}
              style={{
                left: g.frame.x + 10,
                top: g.frame.y + 6,
                lineHeight: `${FRAME_HEAD - 12}px`,
              }}
            >
              {frameTitle.text}
            </span>
          )}
          {g.nodes.map((n) => {
            const node = atlasNodes.get(n.key);
            const card = props.drawing.cards.get(n.key);
            if (node === undefined || card === undefined) return null;
            return (
              <NodeView
                key={n.key}
                placed={n}
                node={node}
                card={card}
                canvas={props}
                highlighting={highlighting}
                onKeyDown={onNodeKey(n.key)}
                onFocus={() => reveal(clickBox(n))}
              />
            );
          })}
          <EdgeLabels {...props} placed={placed} highlighting={highlighting} />
        </div>
      </section>
      <ZoomControls
        onIn={() => zoomBy(STEP_K)}
        onOut={() => zoomBy(1 / STEP_K)}
        onFit={() => {
          touched.current = true;
          if (size !== undefined) setView(fitView(g, area(size)));
        }}
        onReset={() => {
          touched.current = false;
          if (size !== undefined) setView(initialView(g, area(size)));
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

const centreOf = (b: Box): Point => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 });

/** What a node's link covers: an open container's header, else its card. */
const clickBox = (n: PlacedNode): Box => n.label ?? n.box;

const place = (b: Box) => ({ left: b.x, top: b.y, width: b.w, height: b.h });

const LAYER_BORDER: Record<Layer, string> = {
  intent: 'border-layer-intent',
  architecture: 'border-layer-architecture',
  behavior: 'border-layer-behavior',
  reasoning: 'border-layer-reasoning',
};

const layerOfNode = (nodes: ReadonlyMap<string, AtlasNode>, key: string): Layer =>
  layerOf(nodes.get(key)?.entity.kind ?? 'component');

const outOfSpot = (p: CanvasProps, key: string) =>
  p.spotlight !== undefined && spotClass(p.spotlight, key) === 'out';

/** Faded hard: outside the focus while something is focused, or outside the spotlight. */
function dim(p: CanvasProps, key: string, highlighting: boolean): string {
  const outOfFocus = highlighting && !p.highlight.keys.has(key);
  return outOfFocus || outOfSpot(p, key) ? 'opacity-15' : '';
}

/** An open container's frame keeps its members' context: it fades less. */
function frameDim(p: CanvasProps, key: string, highlighting: boolean): string {
  const outOfFocus = highlighting && !p.highlight.keys.has(key);
  return outOfFocus || outOfSpot(p, key) ? 'opacity-40' : '';
}

// ---------------------------------------------------------------- nodes

const SPOT_FILL: Record<SpotClass, string> = {
  root: 'bg-invert text-on-invert',
  kept: 'bg-yellow text-bar',
  shed: 'bg-ground text-secondary',
  out: 'bg-ground text-ink',
};

export const TRUST_ICON: Record<TrustMark, ReactNode> = {
  privileged: <ShieldCheckIcon size={13} aria-hidden />,
  untrusted: <ShieldWarningIcon size={13} aria-hidden />,
  secret: <KeyIcon size={13} aria-hidden />,
};

function NodeView({
  placed,
  node,
  card,
  canvas: p,
  highlighting,
  onKeyDown,
  onFocus,
}: {
  placed: PlacedNode;
  node: AtlasNode;
  card: Card;
  canvas: CanvasProps;
  highlighting: boolean;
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
  const spot = p.spotlight === undefined ? undefined : spotClass(p.spotlight, key);
  const marks = p.marks.get(key);
  const trust = p.trust?.glyphs.get(key) ?? [];
  const steps = p.steps ? p.highlight.steps.get(key) : undefined;
  const mandatory = p.spotlight?.mandatory.has(key) ?? false;
  const selected = p.selected === key;
  const inverse = spot === 'root' || spot === 'kept';

  const border = container
    ? 'border-transparent'
    : node.stub
      ? 'border-dashed border-rail'
      : spot === 'shed'
        ? `border-dashed ${LAYER_BORDER[layerOf(kind)]}`
        : LAYER_BORDER[layerOf(kind)];
  const fill =
    spot === undefined
      ? node.stub
        ? 'bg-ground text-secondary'
        : 'bg-ground text-ink'
      : SPOT_FILL[spot];
  const iconTone = spot === 'root' ? 'text-on-invert' : spot === 'kept' ? 'text-bar' : undefined;

  const words = [
    card.owner === undefined ? title : `${card.owner} / ${title}`,
    kind,
    node.stub ? 'outside' : undefined,
    node.parts === undefined ? undefined : partsText(node.parts),
    spot === undefined || spot === 'out' ? undefined : spot === 'root' ? 'spotlight root' : spot,
    mandatory ? 'mandatory' : undefined,
    ...markWords(marks),
    ...trust,
    steps === undefined ? undefined : `step ${steps.join(', ')}`,
  ].filter((w) => w !== undefined);

  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (p.onPick !== undefined) {
      e.preventDefault();
      p.onPick(key);
      return;
    }
    if (!(e.metaKey || e.ctrlKey)) {
      p.onSelect(key);
      return;
    }
    e.preventDefault();
    void navigate({
      to: '/w/$ws/e/$key',
      params: { ws, key },
      search: (prev: unknown) => carried(shellSearch.parse(prev)),
    });
  };

  const button = `touch-hit flex w-7 shrink-0 items-center justify-center border-l-[1.5px] ${container ? 'border-resting' : LAYER_BORDER[layerOf(kind)]} hover:bg-selection focus-visible:outline-2 focus-visible:outline-accent`;
  const textTone = inverse ? '' : 'text-secondary';
  return (
    <div
      className={`absolute flex items-stretch ${container ? '' : 'border-[1.5px]'} ${border} ${fill} ${dim(p, key, highlighting)} ${selected ? 'outline-[1.5px] outline-accent outline-offset-[3px]' : ''}`}
      style={place(box)}
      data-atlas-node
      data-lit={highlighting ? (p.highlight.keys.has(key) ? 'lit' : 'faded') : undefined}
      // Hover is a mouse's: a touch screen focuses by tapping (the selection).
      onPointerEnter={(e) => {
        if (e.pointerType !== 'touch') p.onHover(key);
      }}
      onPointerLeave={(e) => {
        if (e.pointerType !== 'touch') p.onHover(undefined);
      }}
    >
      {marks !== undefined && marks.findings > 0 && (
        <span aria-hidden className="hazard pointer-events-none absolute inset-y-0 left-0 w-1" />
      )}
      {mandatory && (
        <span
          aria-hidden
          className="pointer-events-none absolute -inset-[5px] border-[1.5px] border-ink"
        />
      )}
      {steps !== undefined && (
        <span
          aria-hidden
          className="t-mono-s pointer-events-none absolute -top-2.5 -left-2 z-10 bg-invert px-1 text-on-invert"
        >
          {steps.join(', ')}
        </span>
      )}
      <Corner marks={marks} trust={trust} />
      <Link
        to="/w/$ws"
        params={{ ws }}
        search={(prev: unknown) => atMap(shellSearch.parse(prev), key)}
        resetScroll={false}
        onClick={onClick}
        onFocus={() => {
          onFocus();
          p.onHover(key);
        }}
        onBlur={() => p.onHover(undefined)}
        onKeyDown={onKeyDown}
        // A card drills into its interior on a double click (the map card has the button).
        onDoubleClick={(e) => {
          if (!node.interior || p.onPick !== undefined) return;
          e.preventDefault();
          p.onDrill(key);
        }}
        draggable={false}
        data-atlas-key={key}
        aria-current={selected ? 'true' : undefined}
        aria-label={words.join(', ')}
        title={title}
        className={`flex min-w-0 flex-1 gap-1.5 outline-offset-2 focus-visible:outline-2 focus-visible:outline-accent ${container ? 'items-center px-2.5' : 'items-start px-2.5 py-[3.5px]'}`}
      >
        <KindIcon
          kind={kind}
          className={`shrink-0 ${container ? '' : 'mt-0.5'} ${iconTone ?? ''}`}
        />
        <span className="flex min-w-0 flex-1 flex-col">
          {card.owner !== undefined && (
            <span className={`t-body truncate leading-[18px] ${textTone}`}>{card.owner}</span>
          )}
          {card.lines.map((line, i) => (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: a title's lines never reorder
              key={i}
              className={`truncate leading-[18px] ${card.mono ? 't-mono' : 't-strong'} ${spot === 'shed' ? 'line-through' : ''}`}
            >
              {line}
            </span>
          ))}
          {node.parts !== undefined && (
            <span
              className={`t-mono flex items-center gap-2.5 whitespace-nowrap leading-4 ${textTone}`}
            >
              <span>{partsText(node.parts)}</span>
              {(node.rolled?.uses ?? 0) > 0 && (
                <span className="flex items-center gap-[3px]">
                  <ArrowRightIcon size={12} aria-hidden />
                  {node.rolled?.uses}
                </span>
              )}
              {(node.rolled?.forbids ?? 0) > 0 && (
                <span className={`flex items-center gap-[3px] ${inverse ? '' : 'text-forbid'}`}>
                  <ProhibitIcon size={12} aria-hidden />
                  {node.rolled?.forbids}
                </span>
              )}
            </span>
          )}
        </span>
      </Link>
      {(node.parts !== undefined || node.open === true) && (
        <button
          type="button"
          aria-label={node.open === true ? `Collapse ${title}` : `Expand ${title}`}
          title={node.open === true ? `Collapse ${title}` : `Expand ${title}`}
          aria-expanded={node.open === true}
          onClick={() => p.onToggle(key, node.open !== true)}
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
          onClick={() => p.onDrill(key)}
          className={button}
        >
          <CaretRightIcon size={14} aria-hidden />
        </button>
      )}
    </div>
  );
}

/** A card's mark and trust glyphs, tagged on its top edge so they never take a title's room. */
function Corner({ marks, trust }: { marks?: NodeMarks; trust: readonly TrustMark[] }) {
  const shown =
    trust.length > 0 ||
    (marks !== undefined && (marks.findings > 0 || marks.diff !== undefined || marks.locked));
  if (!shown) return null;
  return (
    <span className="pointer-events-none absolute -top-2 right-2 z-10 flex h-4 items-center bg-ground px-0.5 text-ink">
      <Glyphs marks={marks} trust={trust} />
    </span>
  );
}

/** A node's mark glyphs (finding, diff letter, lock) and trust glyphs. */
export function Glyphs({ marks, trust }: { marks?: NodeMarks; trust: readonly TrustMark[] }) {
  if (marks === undefined && trust.length === 0) return null;
  return (
    <span aria-hidden className="flex shrink-0 items-center gap-0.5">
      {marks !== undefined && marks.findings > 0 && <HazardSwatch />}
      {marks?.diff !== undefined && (
        <span className="t-mono-s bg-invert px-0.5 text-on-invert">{DIFF_LETTER[marks.diff]}</span>
      )}
      {marks?.locked === true && <LockSimpleIcon size={12} />}
      {trust.map((t) => (
        <span key={t}>{TRUST_ICON[t]}</span>
      ))}
    </span>
  );
}

// ---------------------------------------------------------------- edges

/** Dash per relation (SVG `stroke-dasharray`); absent: solid. */
const DASH: Partial<Record<AtlasRel, string>> = {
  forbids: '6 4',
  implements: '1.5 3',
  exposes: '1.5 3',
  gated: '3 3',
};

type EndMark = 'arrow' | 'prohibit' | 'triangle' | 'square' | 'socket';

/** The glyph at each end: `[at src, at dst]`. */
const ENDS: Record<AtlasRel, [EndMark | undefined, EndMark | undefined]> = {
  uses: [undefined, 'arrow'],
  forbids: [undefined, 'prohibit'],
  implements: [undefined, 'triangle'],
  consumes: [undefined, 'socket'],
  calls: [undefined, 'arrow'],
  // Reading flows from the state into the operation.
  reads: ['arrow', undefined],
  writes: [undefined, 'arrow'],
  exposes: [undefined, 'triangle'],
  gated: [undefined, 'square'],
};

export const REL_LABEL: Record<AtlasRel, string> = {
  uses: 'uses',
  forbids: 'forbids',
  implements: 'implements',
  consumes: 'consumes',
  calls: 'calls',
  reads: 'reads',
  writes: 'writes',
  exposes: 'exposes',
  gated: 'gated by',
};

type EdgeLayerProps = CanvasProps & {
  placed: ReadonlyMap<string, PlacedNode>;
  highlighting: boolean;
};

interface DrawnEdge {
  edge: AtlasEdge;
  points: readonly Point[];
  lit: boolean;
}

/**
 * The edges on show: the resting skeleton the layout routed (those the overlays keep), and,
 * while a node is lit, every edge of its, routed for the moment if the layout left it out.
 */
function drawnEdges(p: EdgeLayerProps): DrawnEdge[] {
  const routes = new Map(p.drawing.geometry.edges.map((e) => [e.id, e.points]));
  const resting = new Set(p.edges.map((e) => e.id));
  const out: DrawnEdge[] = [];
  for (const e of p.drawing.projection.edges) {
    const lit = p.highlight.edges.has(e.id);
    const route = routes.get(e.id);
    if (lit) {
      const a = p.placed.get(e.src);
      const b = p.placed.get(e.dst);
      const points = route ?? (a && b ? elbow(clickBox(a), clickBox(b)) : undefined);
      if (points !== undefined && points.length >= 2) out.push({ edge: e, points, lit });
    } else if (resting.has(e.id)) {
      const points =
        route ??
        (e.rel === 'forbids' ? forbidRoute(p.placed.get(e.src), p.placed.get(e.dst)) : undefined);
      if (points !== undefined && points.length >= 2) out.push({ edge: e, points, lit });
    }
  }
  // Lit edges over the rest.
  return out.sort((a, b) => Number(a.lit) - Number(b.lit));
}

const forbidRoute = (a: PlacedNode | undefined, b: PlacedNode | undefined) =>
  a === undefined || b === undefined ? undefined : elbow(clickBox(a), clickBox(b));

function Edges(p: EdgeLayerProps) {
  const edges = drawnEdges(p);
  return (
    <svg
      aria-hidden
      width={p.drawing.geometry.width}
      height={p.drawing.geometry.height}
      className="pointer-events-none absolute top-0 left-0 overflow-visible"
    >
      {edges.map(({ edge: e, points, lit }) => {
        const crossing = p.trust?.crossings.has(e.id) ?? false;
        const faded =
          (p.highlighting && !lit) || outOfSpot(p, e.src) || outOfSpot(p, e.dst)
            ? 'opacity-15'
            : '';
        // Forbids are red but quiet until their end is focused: the uses read first.
        const paint: EdgePaint =
          e.rel === 'forbids'
            ? lit || crossing
              ? 'forbid'
              : 'forbidQuiet'
            : lit || crossing
              ? 'ink'
              : 'rail';
        const width = crossing ? STROKE * 2 : lit ? STROKE * 1.5 : STROKE;
        return (
          <g key={e.id} className={faded} data-rel={e.rel} data-lit={lit ? '' : undefined}>
            <EdgeLine points={points} rel={e.rel} paint={paint} width={width} />
          </g>
        );
      })}
    </svg>
  );
}

const LABEL = { h: 16, char: 6.6, pad: 8 } as const;

/** Labels on the lit edges, each on its longest run, nudged along it off the others. */
function EdgeLabels(p: EdgeLayerProps) {
  if (!p.highlighting) return null;
  const lit = drawnEdges(p).filter((d) => d.lit);
  const taken: Box[] = [];
  const out: ReactNode[] = [];
  for (const { edge, points } of lit) {
    const text = REL_LABEL[edge.rel];
    const w = text.length * LABEL.char + LABEL.pad;
    const run = longestRun(points);
    if (run === undefined) continue;
    const [a, b] = run;
    let spot: Box | undefined;
    for (const t of [0.5, 0.3, 0.7, 0.15, 0.85]) {
      const cx = a.x + (b.x - a.x) * t;
      const cy = a.y + (b.y - a.y) * t;
      const box = { x: cx - w / 2, y: cy - LABEL.h / 2, w, h: LABEL.h };
      if (!taken.some((o) => overlaps(o, box))) {
        spot = box;
        break;
      }
    }
    if (spot === undefined) continue;
    taken.push(spot);
    out.push(
      <span
        key={edge.id}
        aria-hidden
        data-edge-label={edge.rel}
        className={`t-mono-s pointer-events-none absolute z-20 bg-ground text-center ${edge.rel === 'forbids' ? 'text-forbid' : 'text-ink'}`}
        style={{ left: spot.x, top: spot.y, width: spot.w, lineHeight: `${LABEL.h}px` }}
      >
        {text}
      </span>,
    );
  }
  return <>{out}</>;
}

const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function longestRun(points: readonly Point[]): [Point, Point] | undefined {
  let best: [Point, Point] | undefined;
  let len = -1;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1] as Point;
    const b = points[i] as Point;
    const l = Math.abs(a.x - b.x) + Math.abs(a.y - b.y);
    if (l > len) {
      len = l;
      best = [a, b];
    }
  }
  return best;
}

const STROKE_CLASS = {
  ink: 'stroke-ink',
  rail: 'stroke-rail',
  forbid: 'stroke-forbid',
  forbidQuiet: 'stroke-forbid/50',
};
const FILL_CLASS = {
  ink: 'fill-ink',
  rail: 'fill-rail',
  forbid: 'fill-forbid',
  forbidQuiet: 'fill-forbid/50',
};
type EdgePaint = keyof typeof STROKE_CLASS;

export function EdgeLine({
  points,
  rel,
  paint,
  width = STROKE,
}: {
  points: readonly Point[];
  rel: AtlasRel;
  paint: EdgePaint;
  width?: number;
}) {
  const [atSrc, atDst] = ENDS[rel];
  const first = points[0];
  const second = points[1];
  const last = points[points.length - 1];
  const before = points[points.length - 2];
  if (first === undefined || second === undefined || last === undefined || before === undefined) {
    return null;
  }
  return (
    <>
      <polyline
        points={points.map((q) => `${q.x},${q.y}`).join(' ')}
        className={`fill-none ${STROKE_CLASS[paint]}`}
        strokeWidth={width}
        strokeDasharray={DASH[rel]}
        strokeLinecap="square"
        strokeLinejoin="miter"
      />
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
  // Back along the segment by `b`, then across it by `a`.
  const at = (b: number, a: number) => `${tip.x - ux * b - uy * a},${tip.y - uy * b + ux * a}`;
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
          className={`fill-ground ${stroke}`}
          strokeWidth={STROKE}
        />
      );
    case 'square':
      return (
        <polygon
          points={`${at(0, 3)} ${at(6, 3)} ${at(6, -3)} ${at(0, -3)}`}
          className={`fill-ground ${stroke}`}
          strokeWidth={STROKE}
        />
      );
    case 'socket':
      return (
        <polyline
          points={`${at(6, 4)} ${at(2, 4)} ${at(2, -4)} ${at(6, -4)}`}
          className={`fill-none ${stroke}`}
          strokeWidth={STROKE}
        />
      );
    case 'prohibit': {
      // The prohibit sign at the end it may not reach: a ring on the line, slashed.
      const r = 4.5;
      const cx = tip.x - ux * (r + 1.5);
      const cy = tip.y - uy * (r + 1.5);
      const d = r * Math.SQRT1_2;
      return (
        <g className={stroke} strokeWidth={STROKE}>
          <circle cx={cx} cy={cy} r={r} className="fill-ground" />
          <line x1={cx - d} y1={cy + d} x2={cx + d} y2={cy - d} />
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
  place,
}: {
  onIn: () => void;
  onOut: () => void;
  onFit: () => void;
  onReset: () => void;
  zoom: number;
  place: { top?: number; right?: number; bottom?: number | string; left?: number };
}) {
  const button =
    'touch-hit t-label flex h-7 min-w-7 items-center justify-center px-1.5 text-ink hover:bg-selection focus-visible:outline-2 focus-visible:outline-accent disabled:text-tertiary pointer-coarse:h-9 pointer-coarse:min-w-9';
  return (
    <div
      role="toolbar"
      aria-label="Zoom"
      className="absolute flex items-center border border-resting bg-ground"
      style={place}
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
      <span className="t-mono-s w-10 text-center" aria-live="polite">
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
      <button type="button" onClick={onFit} className={`${button} border-resting border-l`}>
        Fit
      </button>
      <button type="button" onClick={onReset} className={`${button} border-resting border-l`}>
        Reset
      </button>
    </div>
  );
}
