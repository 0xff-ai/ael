import { useEffect, useState } from 'react';

/** Before `b` in the document: above it, in a column. */
const precedes = (a: Element, b: Element): boolean =>
  (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;

/**
 * Keys of the `[data-entity-key]` elements on screen in the scroller `container`, below a bar `bar`
 * high that covers its top, in document order (the first is the topmost). Elements that mount later
 * (suspended lens data) are picked up as they appear.
 */
export function useEntitiesInView(container: HTMLElement | null, bar: number): ReadonlySet<string> {
  const [keys, setKeys] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    if (container === null) {
      return;
    }
    const visible = new Map<Element, string>();
    const publish = () =>
      setKeys(
        new Set(
          Array.from(visible)
            .sort(([a], [b]) => (precedes(a, b) ? -1 : 1))
            .map(([, key]) => key),
        ),
      );
    const intersection = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const key = entry.target.getAttribute('data-entity-key');
          if (entry.isIntersecting && key !== null) {
            visible.set(entry.target, key);
          } else {
            visible.delete(entry.target);
          }
        }
        publish();
      },
      { root: container, rootMargin: `-${bar}px 0px 0px 0px` },
    );
    const observed = new Set<Element>();
    const sync = () => {
      const now = new Set(container.querySelectorAll('[data-entity-key]'));
      for (const el of observed) {
        if (now.has(el)) {
          continue;
        }
        intersection.unobserve(el);
        observed.delete(el);
        visible.delete(el);
      }
      for (const el of now) {
        if (observed.has(el)) {
          continue;
        }
        intersection.observe(el);
        observed.add(el);
      }
      publish();
    };
    const mutation = new MutationObserver(sync);
    mutation.observe(container, { childList: true, subtree: true });
    sync();
    return () => {
      mutation.disconnect();
      intersection.disconnect();
    };
  }, [container, bar]);
  return keys;
}
