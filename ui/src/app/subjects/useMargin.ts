// The Document's margin: which entity it shows, and the connector drawn from the text to it.
import type { FocusEvent, PointerEvent, RefObject } from 'react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { GAP } from './spread';

/** A hover waits this long before the margin follows it, so a sweep does not flicker it. */
const HOVER_DELAY = 90;
const LEAVE_DELAY = 260;

/** What the margin shows, and the element in the text it was found at (null: find it by key). */
export interface Shown {
  key: string;
  el: HTMLElement | null;
}

/** Clear of the column's scroll fades: a connector to a passage under one would point at mist. */
const FADE = 48;

/**
 * The connector's path, in `host` coordinates: from the end of the shown entity's title (or the
 * reference) into the gutter, down or up it, and into the margin level with the card's title.
 * Empty when either end is out of sight.
 */
function connectorPath(
  host: HTMLElement,
  column: HTMLElement,
  pane: HTMLElement,
  shown: Shown,
  view: DOMRect,
): string {
  let el = shown.el;
  if (el === null || !el.isConnected) {
    el = host.querySelector<HTMLElement>(`article[data-entity-key="${CSS.escape(shown.key)}"]`);
  }
  const card = pane.querySelector('[data-grounding] h2');
  if (el === null || card === null) {
    return '';
  }
  // A passage connects from its title's first line; a reference from itself.
  const title = el.tagName === 'ARTICLE' ? (el.querySelector('button span') ?? el) : el;
  const from = title.getClientRects()[0];
  const to = card.getClientRects()[0];
  if (from === undefined || to === undefined) {
    return '';
  }
  const origin = host.getBoundingClientRect();
  const y1 = from.top + from.height / 2;
  const y2 = Math.max(to.top + Math.min(to.height, 26) / 2, pane.getBoundingClientRect().top);
  if (y1 < view.top + FADE || y1 > view.bottom - FADE) {
    return '';
  }
  const edge = column.getBoundingClientRect().right;
  const gutter = edge + GAP / 2;
  const x1 = Math.min(from.right + 8, edge - 4);
  const x2 = pane.getBoundingClientRect().left + 12;
  // Half-pixel coordinates: a 1px line on whole pixels, crisp.
  const px = (coordinate: number, offset: number) => Math.round(coordinate - offset) + 0.5;
  const [ax, bx, cx] = [px(x1, origin.left), px(gutter, origin.left), px(x2, origin.left)];
  const [ay, by] = [px(y1, origin.top), px(y2, origin.top)];
  return `M${ax} ${ay}H${bx}V${by}H${cx}`;
}

/** What the margin can show for an element under the pointer or the focus. */
export function entityAt(target: EventTarget | null): { key: string; el: HTMLElement } | undefined {
  if (!(target instanceof Element)) {
    return undefined;
  }
  const hit = target.closest<HTMLElement>('[data-ref], [data-inline-entity], [data-entity-key]');
  if (hit === null) {
    return undefined;
  }
  const key = hit.dataset.ref ?? hit.dataset.inlineEntity ?? hit.dataset.entityKey;
  return key === undefined ? undefined : { key, el: hit };
}

const inMargin = (target: EventTarget | null) =>
  target instanceof Element && target.closest('[data-margin]') !== null;

/**
 * What the margin shows: the pinned entity, else the one under the pointer or the focus. Each
 * keeps the element it was found at, where the connector leaves the text.
 */
export function useMarginEntity(enabled: boolean) {
  const [hover, setHover] = useState<Shown>();
  const [pin, setPin] = useState<Shown>();
  const timer = useRef<number>(undefined);
  const follow = (target: EventTarget | null, delay: number) => {
    window.clearTimeout(timer.current);
    const hit = entityAt(target);
    if (hit === undefined) {
      return;
    }
    const next = () => setHover((h) => (h?.key === hit.key && h.el === hit.el ? h : hit));
    if (delay === 0) {
      next();
    } else {
      timer.current = window.setTimeout(next, delay);
    }
  };
  useEffect(() => {
    if (pin === undefined) {
      return;
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setPin(undefined);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [pin]);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const onPointerOver = (event: PointerEvent) => {
    if (!enabled || event.pointerType === 'touch') {
      return;
    }
    if (inMargin(event.target)) {
      window.clearTimeout(timer.current);
    } else {
      follow(event.target, HOVER_DELAY);
    }
  };
  const onPointerLeave = () => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setHover(undefined), LEAVE_DELAY);
  };
  const onFocus = (event: FocusEvent) => {
    if (enabled && !inMargin(event.target)) {
      follow(event.target, 0);
    }
  };
  return {
    shown: pin ?? hover,
    pinned: pin !== undefined,
    setPin,
    /** Pins an entity; a second time on what is pinned lets it go. */
    togglePin: (next: Shown) => setPin((p) => (p?.key === next.key ? undefined : next)),
    tracking: { onPointerOver, onPointerLeave, onFocus },
  };
}

/**
 * Draws the connector from the text to the margin's card. It follows the scroll, the margin's own
 * scroll and any reflow, a frame at a time, straight onto the path: no render per frame.
 */
export function useConnector(
  rootRef: RefObject<HTMLElement | null>,
  shown: Shown | undefined,
  margin: boolean,
) {
  const columnRef = useRef<HTMLDivElement>(null);
  const paneRef = useRef<HTMLDivElement>(null);
  const wireRef = useRef<SVGPathElement>(null);
  useLayoutEffect(() => {
    const host = rootRef.current;
    const path = wireRef.current;
    const column = columnRef.current;
    const pane = paneRef.current;
    if (host === null || path === null || column === null || pane === null) {
      return;
    }
    if (!margin || shown === undefined) {
      path.setAttribute('d', '');
      return;
    }
    const scroller = host.closest<HTMLElement>('#page');
    let frame = 0;
    const draw = () => {
      frame = 0;
      const view = (scroller ?? document.documentElement).getBoundingClientRect();
      path.setAttribute('d', connectorPath(host, column, pane, shown, view));
    };
    const schedule = () => {
      if (frame === 0) {
        frame = requestAnimationFrame(draw);
      }
    };
    draw();
    // The card lays out after this commit (its code loads): once more when it settles.
    schedule();
    scroller?.addEventListener('scroll', schedule, { passive: true });
    pane.addEventListener('scroll', schedule, { passive: true });
    const resize = new ResizeObserver(schedule);
    resize.observe(host);
    resize.observe(pane);
    return () => {
      cancelAnimationFrame(frame);
      scroller?.removeEventListener('scroll', schedule);
      pane.removeEventListener('scroll', schedule);
      resize.disconnect();
    };
  }, [rootRef, shown, margin]);
  return { columnRef, paneRef, wireRef };
}
