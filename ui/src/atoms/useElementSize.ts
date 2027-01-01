import type { RefObject } from 'react';
import { useLayoutEffect, useState } from 'react';

export interface Size {
  w: number;
  h: number;
}

/**
 * An element's client size, kept current; undefined until it has been measured. That is before the
 * first paint, or, with `inPanes`, in the second frame: the shell's panes take their widths after
 * the first, and until then the element is as wide as the window. An element that a
 * `key` replaces is not measured again: measure one around it.
 */
export function useElementSize(
  elementRef: RefObject<HTMLElement | null>,
  { inPanes = false }: { inPanes?: boolean } = {},
): Size | undefined {
  const [size, setSize] = useState<Size>();
  useLayoutEffect(() => {
    const el = elementRef.current;
    if (el === null) {
      return;
    }
    const read = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    const observer = new ResizeObserver(read);
    const start = () => {
      read();
      observer.observe(el);
    };
    let frame = 0;
    if (inPanes) {
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(start);
      });
    } else {
      start();
    }
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [elementRef, inPanes]);
  return size;
}
