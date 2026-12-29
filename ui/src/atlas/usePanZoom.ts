// The atlas viewport's own pan and zoom: wheel, drag, pinch and the zoom controls, on one
// transform. It opens a new drawing framed, and reframes it on a resize until the reader moves it.
import type { MouseEvent, PointerEvent, RefObject } from 'react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Box, Point } from '../diagrams/geometry';
import type { AtlasGeometry } from './elk';
import type { Area, View } from './view';
import { clampK, fitView, initialView } from './view';

/** Widths along the viewport's edges that floating chrome covers. */
export interface Inset {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

interface Size {
  w: number;
  h: number;
}

/** Pointer travel before a press becomes a pan (and its click is swallowed): a finger wobbles. */
const DRAG = { mouse: 4, touch: 10 };
/** Room kept around a node panned into view. */
const REVEAL = 24;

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

/** The part of the viewport no chrome covers. */
const clearArea = (size: Size, inset: Inset): Area => ({
  x: inset.left,
  y: inset.top,
  w: Math.max(80, size.w - inset.left - inset.right),
  h: Math.max(80, size.h - inset.top - inset.bottom),
});

/** The shift that brings `[start, end]` inside `[lo, hi]`; a longer one aligns to `lo`. */
function shiftInto(start: number, end: number, lo: number, hi: number): number {
  if (start < lo) {
    return lo - start;
  }
  return end > hi ? Math.max(hi - end, lo - start) : 0;
}

function useElementSize(elementRef: RefObject<HTMLElement | null>): Size | undefined {
  const [size, setSize] = useState<Size>();
  useLayoutEffect(() => {
    const el = elementRef.current;
    if (el === null) {
      return;
    }
    const read = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, [elementRef]);
  return size;
}

/** Whether a press can start a pan or a click: any finger or pen, or the mouse's main button. */
export const isPrimaryPress = (event: PointerEvent) =>
  event.pointerType !== 'mouse' || event.button === 0;

/** One pointer pans once it travels past DRAG; two pinch about their midpoint. */
function usePointerGestures(
  viewportRef: RefObject<HTMLElement | null>,
  view: View,
  onMove: (view: View) => void,
) {
  const pointers = useRef(new Map<number, Point>());
  const gesture = useRef<{
    from: View;
    start: Point;
    span: number;
    moved: boolean;
    slop: number;
  }>(null);
  const swallowClick = useRef(false);

  const track = (event: PointerEvent) => {
    const rect = viewportRef.current?.getBoundingClientRect();
    pointers.current.set(event.pointerId, {
      x: event.clientX - (rect?.left ?? 0),
      y: event.clientY - (rect?.top ?? 0),
    });
  };
  const midpoint = (): { at: Point; span: number } => {
    const [first = { x: 0, y: 0 }, second = first] = pointers.current.values();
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

  const onPointerDown = (event: PointerEvent) => {
    if (!isPrimaryPress(event)) {
      return;
    }
    track(event);
    swallowClick.current = false;
    begin(event.pointerType);
  };
  const onPointerMove = (event: PointerEvent) => {
    const active = gesture.current;
    if (!pointers.current.has(event.pointerId) || active === null) {
      return;
    }
    track(event);
    const { at, span } = midpoint();
    const { from, start } = active;
    const pinching = pointers.current.size > 1;
    if (!active.moved) {
      if (!pinching && Math.hypot(at.x - start.x, at.y - start.y) < active.slop) {
        return;
      }
      active.moved = true;
      viewportRef.current?.setPointerCapture(event.pointerId);
    }
    const zoom = pinching && active.span > 0 ? from.k * (span / active.span) : from.k;
    const zoomed = zoomAt(from, zoom, start, false);
    onMove({ ...zoomed, x: zoomed.x + at.x - start.x, y: zoomed.y + at.y - start.y });
  };
  const onPointerEnd = (event: PointerEvent) => {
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
  /** The click that ends a pan reaches nothing. */
  const onClickCapture = (event: MouseEvent) => {
    if (!swallowClick.current) {
      return;
    }
    swallowClick.current = false;
    event.preventDefault();
    event.stopPropagation();
  };
  return { onPointerDown, onPointerMove, onPointerEnd, onClickCapture };
}

export function usePanZoom(geometry: AtlasGeometry, inset: Inset, floor: number) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const size = useElementSize(viewportRef);
  const [view, setView] = useState<View>({ x: 0, y: 0, k: 1, smooth: false });
  // The reader panned or zoomed since the drawing opened: a resize then keeps their view.
  const touched = useRef(false);
  const { top, right, bottom, left } = inset;

  // A new drawing (another level, a container opened) opens framed, and tracks viewport/toolbar
  // resizes until the reader pans or zooms it.
  const opened = useRef<readonly unknown[]>(null);
  useLayoutEffect(() => {
    if (size === undefined) {
      return;
    }
    const last = opened.current;
    const next = [geometry, size.w, size.h, top, right, bottom, left, floor];
    const sameDrawing = last?.[0] === geometry;
    if (sameDrawing && (touched.current || last.every((value, i) => value === next[i]))) {
      return;
    }
    opened.current = next;
    touched.current = false;
    const area = clearArea(size, { top, right, bottom, left });
    setView({ ...initialView(geometry, area, floor), smooth: false });
  }, [geometry, size, top, right, bottom, left, floor]);

  // Wheel zooms about the cursor; it must cancel the page's scroll, so it is not passive.
  useEffect(() => {
    const el = viewportRef.current;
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
      const at = { x: event.clientX - rect.left, y: event.clientY - rect.top };
      touched.current = true;
      setView((previousView) => zoomAt(previousView, previousView.k * factor, at, false));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  const gestures = usePointerGestures(viewportRef, view, (next) => {
    touched.current = true;
    setView(next);
  });

  /** Pans just enough to show `box` (drawing coordinates) clear of the floating chrome. */
  const reveal = useCallback(
    (box: Box) => {
      if (size === undefined) {
        return;
      }
      setView((previousView) => {
        const { x, y, k } = previousView;
        const x0 = x + box.x * k;
        const y0 = y + box.y * k;
        const dx = shiftInto(x0, x0 + box.w * k, left + REVEAL, size.w - right - REVEAL);
        const dy = shiftInto(y0, y0 + box.h * k, top + REVEAL, size.h - bottom - REVEAL);
        return dx === 0 && dy === 0
          ? previousView
          : { ...previousView, x: x + dx, y: y + dy, smooth: true };
      });
    },
    [size, left, top, right, bottom],
  );

  /** Zooms about the viewport's centre. */
  const zoomBy = (factor: number) => {
    touched.current = true;
    const centre = { x: (size?.w ?? 0) / 2, y: (size?.h ?? 0) / 2 };
    setView((previousView) => zoomAt(previousView, previousView.k * factor, centre, true));
  };
  /** Shows the whole drawing. */
  const fit = () => {
    touched.current = true;
    if (size !== undefined) {
      setView(fitView(geometry, clearArea(size, inset)));
    }
  };
  /** Returns to the view the drawing opened at. */
  const reset = () => {
    touched.current = false;
    if (size !== undefined) {
      setView(initialView(geometry, clearArea(size, inset), floor));
    }
  };
  return { viewportRef, view, gestures, reveal, zoomBy, fit, reset };
}
