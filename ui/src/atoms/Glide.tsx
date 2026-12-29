// One hover highlight per list, after Fluid Functionalism's fluid hover: a single fill travels to
// the lit item instead of each item repainting its own, so the highlight never blinks off
// between items. Items are read from the DOM each time the highlight moves, so lists that mount,
// unmount or virtualise rows need no registration.
//
// The fill sits behind the items (the container is its own stacking context), so an item's own
// selected fill covers it. Touch input never lights anything: a tap is not a hover. Its timing is
// `motion-glide` in the tokens; a new hover session fades in where it lands instead of travelling
// from the last one.
import type { MouseEvent, PointerEvent, ReactNode } from 'react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { Box } from './nearestItem';
import { nearestItem } from './nearestItem';

interface Lit extends Box {
  on: boolean;
  /** A new hover session: the fill appears in place instead of travelling from the last one. */
  fresh: boolean;
}

interface GlideProps {
  /**
   * `pointer`: the `data-glide-item` nearest the mouse is lit, and a click in a gap between
   * items lands on the lit one. `highlighted`: the fill follows the item a Base UI list marks
   * `data-highlighted`, which the list moves for both mouse and keyboard.
   */
  source?: 'pointer' | 'highlighted';
  /** The fill's background class. */
  fill: string;
  className?: string;
  children: ReactNode;
}

const boxIn = (el: Element, frame: DOMRect): Box => {
  const r = el.getBoundingClientRect();
  return { top: r.top - frame.top, left: r.left - frame.left, width: r.width, height: r.height };
};

/** What a gap click activates: the item itself when it is the control, else its first one. */
const activator = (item: Element): HTMLElement | null =>
  item.matches('a, button') ? (item as HTMLElement) : item.querySelector('a, button');

export function Glide({ source = 'pointer', fill, className = '', children }: GlideProps) {
  const container = useRef<HTMLDivElement>(null);
  const pointer = useRef<{ x: number; y: number } | null>(null);
  const litItem = useRef<Element | null>(null);
  const [lit, setLit] = useState<Lit | null>(null);

  const show = useCallback((item: Element | null, fresh: boolean) => {
    const frame = container.current?.getBoundingClientRect();
    litItem.current = item;
    if (item === null || frame === undefined) {
      setLit((l) => (l === null || !l.on ? l : { ...l, on: false }));
      return;
    }
    const b = boxIn(item, frame);
    setLit((l) =>
      l?.on &&
      !fresh &&
      l.top === b.top &&
      l.left === b.left &&
      l.width === b.width &&
      l.height === b.height
        ? l
        : { ...b, on: true, fresh: fresh || l === null || !l.on },
    );
  }, []);

  const measure = useCallback(
    (fresh: boolean) => {
      const root = container.current;
      if (root === null) {
        return;
      }
      if (source === 'highlighted') {
        show(root.querySelector('[data-highlighted]'), fresh);
        return;
      }
      const p = pointer.current;
      if (p === null) {
        show(null, false);
        return;
      }
      const items = [...root.querySelectorAll('[data-glide-item]')];
      const frame = root.getBoundingClientRect();
      const i = nearestItem(
        items.map((el) => boxIn(el, frame)),
        { x: p.x - frame.left, y: p.y - frame.top },
        'y',
      );
      show(items[i] ?? null, fresh);
    },
    [source, show],
  );

  // Pointer events arrive faster than frames: the item is picked once per frame, at the latest
  // position, and a hover session that starts within the frame stays fresh.
  const pending = useRef<{ frame: number; fresh: boolean } | null>(null);
  const measureNextFrame = (fresh: boolean) => {
    if (pending.current !== null) {
      pending.current.fresh ||= fresh;
      return;
    }
    const next = { frame: 0, fresh };
    next.frame = requestAnimationFrame(() => {
      pending.current = null;
      measure(next.fresh);
    });
    pending.current = next;
  };
  const cancelMeasure = () => {
    if (pending.current !== null) {
      cancelAnimationFrame(pending.current.frame);
    }
    pending.current = null;
  };
  useEffect(
    () => () => {
      if (pending.current !== null) {
        cancelAnimationFrame(pending.current.frame);
      }
    },
    [],
  );

  // Base UI moves `data-highlighted` itself; follow it.
  useEffect(() => {
    const root = container.current;
    if (source !== 'highlighted' || root === null) {
      return;
    }
    const observer = new MutationObserver(() => measure(false));
    observer.observe(root, { subtree: true, attributeFilter: ['data-highlighted'] });
    measure(true);
    return () => observer.disconnect();
  }, [source, measure]);

  // Content scrolling under a still pointer changes what is under it.
  const on = lit?.on ?? false;
  useEffect(() => {
    if (!on) {
      return;
    }
    const onScroll = () => measure(false);
    document.addEventListener('scroll', onScroll, { capture: true, passive: true });
    return () => document.removeEventListener('scroll', onScroll, { capture: true });
  }, [on, measure]);

  const mouse = (e: PointerEvent) => source === 'pointer' && e.pointerType === 'mouse';
  const onPointerEnter = (e: PointerEvent) => {
    if (!mouse(e)) {
      return;
    }
    pointer.current = { x: e.clientX, y: e.clientY };
    measureNextFrame(true);
  };
  const onPointerMove = (e: PointerEvent) => {
    if (!mouse(e)) {
      return;
    }
    pointer.current = { x: e.clientX, y: e.clientY };
    measureNextFrame(false);
  };
  const onPointerLeave = (e: PointerEvent) => {
    if (!mouse(e)) {
      return;
    }
    pointer.current = null;
    cancelMeasure();
    show(null, false);
  };
  // What is lit is what a click hits: a click between items goes to the lit one.
  const onClick = (e: MouseEvent) => {
    if (source !== 'pointer' || !(e.target instanceof Element)) {
      return;
    }
    if (e.target.closest('[data-glide-item]') !== null || litItem.current === null) {
      return;
    }
    activator(litItem.current)?.click();
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the click only forwards to an item's own control, which keyboard users reach directly.
    // biome-ignore lint/a11y/useKeyWithClickEvents: as above.
    <div
      ref={container}
      className={`relative isolate ${className}`}
      onPointerEnter={onPointerEnter}
      onPointerMove={onPointerMove}
      onPointerLeave={onPointerLeave}
      onClick={onClick}
    >
      {lit !== null && (
        <span
          aria-hidden
          data-glide=""
          data-lit={lit.on ? '' : undefined}
          data-fresh={lit.fresh ? '' : undefined}
          className={`motion-glide pointer-events-none absolute top-0 left-0 -z-10 ${fill}`}
          style={{
            width: lit.width,
            height: lit.height,
            translate: `${lit.left}px ${lit.top}px`,
            opacity: lit.on ? 1 : 0,
          }}
        />
      )}
      {children}
    </div>
  );
}
