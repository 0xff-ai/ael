// Whether an element has been on screen. What costs the server much is asked for then, not when its
// passage mounts ahead of the view.
import type { RefObject } from 'react';
import { useEffect, useState } from 'react';

/** True once `ref`'s element has come on screen; at once where nothing can observe it. */
export function useSeen(ref: RefObject<Element | null>): boolean {
  const [seen, setSeen] = useState(() => typeof IntersectionObserver === 'undefined');
  useEffect(() => {
    const el = ref.current;
    if (seen || el === null) {
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        setSeen(true);
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref, seen]);
  return seen;
}
