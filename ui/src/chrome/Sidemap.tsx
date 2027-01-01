// The sidemap: the whole document, in the Explorer's order, as one short line per entity down
// its column at the left edge. A row leads with its facet colour; its bar is the entity's edges against
// the busiest one; marks tint it (findings hazard, a diff in ink, a pin in secondary).
// The band of rows on screen is the viewport window: a selection-tint field with an accent edge.
// Hovering names a row; a click goes to it (in the whole spec, a smooth scroll to its passage);
// a drag scrubs the document. Drawn in whole device pixels from token colours read at draw time,
// so it is crisp at any pixel ratio and redraws when the theme or the ratio changes.
// Pointer-only: the Explorer's rows are the keyboard path to the same entities.
import { clsx } from 'clsx';
import type { PointerEvent, RefObject } from 'react';
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { match } from 'ts-pattern';
import type { Layer } from '../ael/keys';
import { keyOf, layerOf } from '../ael/keys';
import type { MarkData } from '../ael/marks';
import { titleOf } from '../ael/title';
import { KindIcon, kindLabel, layerText } from '../atoms';
import type { SidemapEntry, SidemapLayout } from './sidemapLayout';
import { deviceRect, rowAt, SIDEMAP, sidemapLayout, viewportBand } from './sidemapLayout';

interface SidemapProps {
  /** Entities by section, in reading order. */
  groups: readonly (readonly SidemapEntry[])[];
  /** Entities on screen: the viewport window. */
  here: ReadonlySet<string>;
  marks: MarkData;
  width: number;
  /** A click (`scrub` false) or a drag passing over a row (`scrub` true). */
  onSelect: (key: string, opts: { scrub: boolean }) => void;
}

/** Pointer travel that turns a press into a scrub. */
const DRAG = 3;

export function Sidemap({ groups, here, marks, width, onSelect }: SidemapProps) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const height = useHeight(box);
  const layout = useMemo(() => sidemapLayout(groups, { width, height }), [groups, width, height]);
  const details = useMemo(
    () =>
      new Map(
        groups.flatMap((g) => g.map(({ detail }) => [keyOf(detail.entity.key), detail] as const)),
      ),
    [groups],
  );
  // Re-renders (and so redraws, below) when the theme flips; colours are read at draw time.
  const theme = useSyncExternalStore(subscribeTheme, () => document.documentElement.dataset.theme);
  const dpr = useSyncExternalStore(subscribeRatio, () => window.devicePixelRatio);
  const [hover, setHover] = useState<{ key: string; left: number; y: number } | null>(null);
  const press = useRef<{ y: number; scrubbing: boolean; last?: string } | null>(null);

  useEffect(() => {
    if (canvas.current !== null && theme !== undefined) {
      draw(canvas.current, layout, dpr, here, marks, hover?.key);
    }
  }, [layout, dpr, here, marks, hover, theme]);

  const rowFor = (event: PointerEvent<HTMLCanvasElement>) =>
    rowAt(layout, event.nativeEvent.offsetY);

  const onPointerDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (event.button !== 0) {
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    press.current = { y: event.clientY, scrubbing: false };
  };
  const onPointerMove = (event: PointerEvent<HTMLCanvasElement>) => {
    const row = rowFor(event);
    const right = box.current?.getBoundingClientRect().right;
    setHover(
      row === undefined || right === undefined
        ? null
        : { key: row.key, left: right + 6, y: event.clientY },
    );
    const activePress = press.current;
    if (activePress === null) {
      return;
    }
    if (!activePress.scrubbing && Math.abs(event.clientY - activePress.y) < DRAG) {
      return;
    }
    activePress.scrubbing = true;
    if (row !== undefined && row.key !== activePress.last) {
      activePress.last = row.key;
      onSelect(row.key, { scrub: true });
    }
  };
  const onPointerUp = (event: PointerEvent<HTMLCanvasElement>) => {
    const activePress = press.current;
    press.current = null;
    if (activePress === null || activePress.scrubbing) {
      return;
    }
    const row = rowFor(event);
    if (row !== undefined) {
      onSelect(row.key, { scrub: false });
    }
  };

  const hovered = hover === null ? undefined : details.get(hover.key);
  const title = hovered === undefined ? undefined : titleOf(hovered.entity);
  return (
    <div ref={box} className="relative min-h-0 flex-1 overflow-y-auto overflow-x-hidden">
      <canvas
        ref={canvas}
        role="img"
        aria-label="Map of the document"
        width={Math.round(width * dpr)}
        height={Math.round(layout.height * dpr)}
        style={{ width, height: layout.height }}
        className={clsx('block touch-none', hover !== null && 'cursor-pointer')}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={() => {
          press.current = null;
        }}
        onPointerLeave={() => setHover(null)}
      />
      {hover !== null && hovered !== undefined && title !== undefined && (
        <div
          aria-hidden
          className="surface-popup pointer-events-none fixed z-30 flex items-center gap-1.5 px-2 py-0.5 whitespace-nowrap"
          style={{ left: hover.left, top: hover.y - 11 }}
        >
          <KindIcon kind={hovered.entity.key.kind} />
          <span className={clsx('t-note', layerText(hovered.entity.key.kind))}>
            {kindLabel(hovered.entity.key.kind)}
          </span>
          <span className={title.mono ? 't-mono' : 't-body'}>{title.text}</span>
        </div>
      )}
    </div>
  );
}

/** The element's height, measured before the first paint, then tracked as the column resizes. */
function useHeight(ref: RefObject<HTMLElement | null>): number {
  const [height, setHeight] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) {
      return;
    }
    setHeight(el.clientHeight);
    const observer = new ResizeObserver(([entry]) => {
      if (entry !== undefined) {
        setHeight(Math.floor(entry.contentRect.height));
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  return height;
}

const LAYER_VAR: Record<Layer, string> = {
  intent: '--ael-layer-intent',
  architecture: '--ael-layer-architecture',
  behavior: '--ael-layer-behavior',
  reasoning: '--ael-layer-reasoning',
};

function draw(
  el: HTMLCanvasElement,
  layout: SidemapLayout,
  dpr: number,
  here: ReadonlySet<string>,
  marks: MarkData,
  hovered: string | undefined,
) {
  const ctx = el.getContext('2d');
  if (ctx === null) {
    return;
  }
  const style = getComputedStyle(el);
  const color = (name: string) => style.getPropertyValue(name).trim();
  const resting = color('--ael-resting');
  const accent = color('--ael-accent');
  const ink = color('--ael-ink');
  const secondary = color('--ael-secondary');
  const hazard = hazardPattern(ctx, ink, color('--ael-ground'), dpr);
  const fill = (x: number, y: number, w: number, h: number) =>
    ctx.fillRect(...deviceRect(x, y, w, h, dpr));
  const barFill = (key: string) =>
    match({
      hovered: key === hovered,
      here: here.has(key),
      changed: marks.diff?.has(key),
      pinned: marks.pinned?.has(key),
    })
      .with({ hovered: true }, () => ink)
      .with({ here: true }, () => accent)
      .with({ changed: true }, () => ink)
      .with({ pinned: true }, () => secondary)
      .otherwise(() => resting);
  const { row: rowH } = layout.rung;

  ctx.clearRect(0, 0, el.width, el.height);
  const band = viewportBand(layout, here);
  if (band !== undefined) {
    // The viewport window: the rows on screen on a selection field, an accent edge beside them.
    const pad = Math.max(2, layout.rung.gap + 1);
    ctx.fillStyle = color('--ael-selection');
    fill(0, band.top - pad, layout.width, band.bottom - band.top + 2 * pad);
    ctx.fillStyle = accent;
    fill(0, band.top - pad, 2, band.bottom - band.top + 2 * pad);
  }
  const barX = SIDEMAP.inset + SIDEMAP.lead + SIDEMAP.leadGap;
  for (const row of layout.rows) {
    ctx.fillStyle = color(LAYER_VAR[layerOf(row.kind)]);
    fill(SIDEMAP.inset + row.indent, row.y, SIDEMAP.lead, rowH);
    if (marks.health?.has(row.key) && hazard !== null) {
      ctx.fillStyle = hazard;
      fill(barX + row.indent, row.y, row.bar, rowH);
      continue;
    }
    ctx.fillStyle = barFill(row.key);
    fill(barX + row.indent, row.y, row.bar, rowH);
  }
}

/** The error hazard (135deg, 4px ink / 4px ground) as a device-pixel canvas pattern. */
function hazardPattern(ctx: CanvasRenderingContext2D, ink: string, ground: string, dpr: number) {
  const size = Math.round(8 * dpr);
  const tile = new OffscreenCanvas(size, size);
  const tileCtx = tile.getContext('2d');
  if (tileCtx === null) {
    return null;
  }
  tileCtx.fillStyle = ground;
  tileCtx.fillRect(0, 0, size, size);
  tileCtx.fillStyle = ink;
  const half = size / 2;
  // Two parallelograms make a seamless 135deg stripe across the tile.
  for (const offset of [0, size]) {
    tileCtx.beginPath();
    tileCtx.moveTo(offset - size, size);
    tileCtx.lineTo(offset - size + half, size);
    tileCtx.lineTo(offset + half, 0);
    tileCtx.lineTo(offset, 0);
    tileCtx.closePath();
    tileCtx.fill();
  }
  return ctx.createPattern(tile, 'repeat');
}

function subscribeTheme(onChange: () => void) {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  return () => observer.disconnect();
}

/** Fires when the window moves to a screen with another pixel ratio, or the page zooms. */
function subscribeRatio(onChange: () => void) {
  const query = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
  query.addEventListener('change', onChange);
  return () => query.removeEventListener('change', onChange);
}
