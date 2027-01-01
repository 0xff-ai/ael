// The reader's place in the workspace: what they last pressed, else what sits at its top. When the
// Explorer's sash narrows the workspace (or widens it back) the text rewraps; the place stays
// where it was on screen.
import type { PointerEvent } from 'react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';

/** An element, where it sits on screen, and how wide its scroller was then. */
interface Anchor {
  at: Element;
  top: number;
  width: number;
}
const anchorOf = (at: Element, scroller: HTMLElement): Anchor => ({
  at,
  top: at.getBoundingClientRect().top,
  width: scroller.clientWidth,
});
/** Scrolls `scroller` so the anchor is where it was on screen, and keeps it there. */
function putBack(scroller: HTMLElement, anchor: { current: Anchor | undefined }) {
  const kept = anchor.current;
  if (kept === undefined || !kept.at.isConnected || !scroller.contains(kept.at)) {
    return;
  }
  scroller.scrollTop += kept.at.getBoundingClientRect().top - kept.top;
  anchor.current = anchorOf(kept.at, scroller);
}

/**
 * Keeps the reader's place in `scroller`, below a bar `bar` high, as its width changes. Returns that
 * width.
 */
export function useKeptPlace(scroller: HTMLElement | null, bar: number) {
  const [width, setWidth] = useState(0);
  const anchor = useRef<Anchor>(undefined);
  useEffect(() => {
    if (scroller === null) {
      return;
    }
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        // A scroll the rewrap made (the browser keeping its own anchor) is not the reader's.
        const anchoredWidth = anchor.current?.width;
        if (anchoredWidth !== undefined && anchoredWidth !== scroller.clientWidth) {
          return;
        }
        const box = scroller.getBoundingClientRect();
        const at = document.elementFromPoint(box.left + 48, box.top + bar + 24);
        if (at !== null && scroller.contains(at)) {
          anchor.current = anchorOf(at, scroller);
        }
      });
    };
    scroller.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      scroller.removeEventListener('scroll', onScroll);
    };
  }, [scroller, bar]);
  useLayoutEffect(() => {
    if (scroller === null) {
      return;
    }
    let observed = scroller.clientWidth;
    setWidth(observed);
    const observer = new ResizeObserver(() => {
      if (scroller.clientWidth === observed) {
        return;
      }
      observed = scroller.clientWidth;
      putBack(scroller, anchor);
      setWidth(observed);
    });
    observer.observe(scroller);
    return () => observer.disconnect();
  }, [scroller]);
  useLayoutEffect(() => {
    void width;
    if (scroller !== null) {
      putBack(scroller, anchor);
    }
  }, [width, scroller]);
  const onPointerDown = (event: PointerEvent) => {
    if (scroller !== null && event.target instanceof Element) {
      anchor.current = anchorOf(event.target, scroller);
    }
  };
  return { width, onPointerDown };
}
