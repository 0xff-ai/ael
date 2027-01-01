// Where the reader is in the document: its sections and entries in order, and the one at the top of
// the view, under the page's bar.
import type { RefObject } from 'react';
import { useLayoutEffect, useState } from 'react';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { itemId, LANDING } from '../../reading/DocItem';
import { sectionId } from '../../reading/DocSection';
import type { Section } from '../../reading/order';
import { entitiesOf } from '../../reading/order';

/** A section or an entry: what the reader can be at, and jump to. */
export interface Stop {
  /** Its element's id. */
  id: string;
  /** The sections it stands in, outermost first; a section's own is the last. */
  path: readonly Section[];
  /** Absent for a section. */
  entry?: ShowEntityDetail;
}

/** Every stop of the document, in its order. A section's lead is the section's own stop. */
export function stopsOf(sections: readonly Section[], above: readonly Section[] = []): Stop[] {
  return sections.flatMap((section) => {
    const path = [...above, section];
    return [
      { id: sectionId(section.id), path },
      ...section.items.map((entry) => ({ id: itemId(keyOf(entry.entity.key)), path, entry })),
      ...stopsOf(section.sections, path),
    ];
  });
}

/** The entry a stop stands for: its own, else the first of the section it heads. */
export function entryOf({ entry, path }: Stop): string | undefined {
  const section = path.at(-1);
  const detail = entry ?? (section && entitiesOf([section])[0]);
  return detail && keyOf(detail.entity.key);
}

/** A stop is reached this much before a jump would leave it: a landing is a pixel or two off. */
const NEAR = 8;
/** How far down the view, as a share of it, the next stop takes over from one whose title is gone. */
const NEXT = 0.3;

/**
 * The stop at the top of the view: the last whose element starts no lower than where a jump to it
 * leaves it, or the one after where that one's title has scrolled away. Read once a frame while the
 * page scrolls or reflows, in O(log stops) measurements.
 */
export function useStop(
  barRef: RefObject<HTMLElement | null>,
  stops: readonly Stop[],
): Stop | undefined {
  const [stop, setStop] = useState<Stop>();
  useLayoutEffect(() => {
    const bar = barRef.current;
    const page = bar?.closest<HTMLElement>('#page') ?? null;
    const text = bar?.closest('main') ?? null;
    if (bar === null || page === null || text === null) {
      return;
    }
    let frame = 0;
    const read = () => {
      frame = 0;
      const top = bar.getBoundingClientRect().bottom;
      const line = top + LANDING + NEAR;
      // Stops come in the document's order, so their tops ascend.
      let [low, high] = [0, stops.length];
      while (low < high) {
        const middle = (low + high) >> 1;
        const el = document.getElementById(stops[middle]?.id ?? '');
        if (el !== null && el.getBoundingClientRect().top <= line) {
          low = middle + 1;
        } else {
          high = middle;
        }
      }
      const topOf = (i: number) =>
        document.getElementById(stops[i]?.id ?? '')?.getBoundingClientRect().top ?? Infinity;
      // Its title has gone under the bar and the next one stands near the top: the reader is at that.
      const passed = topOf(low - 1) < top && topOf(low) < top + page.clientHeight * NEXT;
      setStop(stops[Math.max(0, passed ? low : low - 1)]);
    };
    const schedule = () => {
      if (frame === 0) {
        frame = requestAnimationFrame(read);
      }
    };
    read();
    page.addEventListener('scroll', schedule, { passive: true });
    const resize = new ResizeObserver(schedule);
    resize.observe(text);
    return () => {
      cancelAnimationFrame(frame);
      page.removeEventListener('scroll', schedule);
      resize.disconnect();
    };
  }, [barRef, stops]);
  return stop;
}
