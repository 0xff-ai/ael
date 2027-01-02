// The inspector follows the reader: the entry they have scrolled to becomes the document's place.
import { useEffect, useEffectEvent, useRef } from 'react';
import { itemId } from '../../reading/DocItem';

declare module '@tanstack/react-router' {
  interface HistoryState {
    /** The place came from the reader's scroll, not from a click, a link or a jump. */
    scrolled?: boolean;
  }
}

/** A place holds this long before the inspector takes it, so a sweep does not run through them all. */
const SETTLE = 150;

/** What the reader has asked for by name. It holds until they scroll it out of view. */
interface Asked {
  key: string;
  /** It has been in view, or the reader has taken over the scroll that was going there. */
  reached: boolean;
}

function inView(key: string): boolean {
  const entry = document.getElementById(itemId(key));
  const page = entry?.closest<HTMLElement>('#page');
  if (!(entry && page)) {
    return false;
  }
  const { top, bottom } = entry.getBoundingClientRect();
  const view = page.getBoundingClientRect();
  const bar = Number.parseFloat(page.style.getPropertyValue('--page-top')) || 0;
  return bottom > view.top + bar + 24 && top < view.bottom - 24;
}

/** The reader's own acts on the page, which end a scroll that was not theirs. */
const ACTS = ['wheel', 'touchmove', 'pointerdown', 'keydown'] as const;

/**
 * Calls `onFollow` with `reading`, the entry the reader is at, once they stay there. While `follows`
 * is false nothing moves, and as it turns true again the reader's place is taken at once. An `at`
 * that did not come from here was asked for, by a click or a link: it stays while it is in view.
 */
export function useReading({
  at,
  reading,
  follows,
  onFollow,
}: {
  at: string | undefined;
  reading: string | undefined;
  follows: boolean;
  onFollow: (key: string) => void;
}): void {
  const followed = useRef<string>(undefined);
  const asked = useRef<Asked>(undefined);
  useEffect(() => {
    const fromFollow = at !== undefined && at === followed.current;
    followed.current = undefined;
    asked.current = at === undefined || fromFollow ? undefined : { key: at, reached: false };
  }, [at]);
  useEffect(() => {
    const reach = () => {
      if (asked.current !== undefined) {
        asked.current.reached = true;
      }
    };
    const mounted = new AbortController();
    for (const act of ACTS) {
      window.addEventListener(act, reach, { passive: true, signal: mounted.signal });
    }
    return () => mounted.abort();
  }, []);
  const settle = useEffectEvent((key: string) => {
    const held = asked.current;
    if (held !== undefined) {
      const seen = inView(held.key);
      held.reached ||= seen;
      if (seen || !held.reached) {
        return;
      }
    }
    if (key !== at) {
      followed.current = key;
      onFollow(key);
    }
  });
  useEffect(() => {
    if (!follows) {
      return () => {
        asked.current = undefined;
      };
    }
    if (reading === undefined) {
      return;
    }
    const timer = window.setTimeout(() => settle(reading), SETTLE);
    return () => window.clearTimeout(timer);
  }, [reading, follows]);
}
