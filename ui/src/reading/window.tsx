// The reading document's window: only the passages near the reader's view are mounted. One
// observer watches every passage against its scroll column, a view's height ahead and behind;
// a passage that drifts out leaves a placeholder at its last measured height, so nothing
// around it moves, and comes back as it nears again. The placeholder carries the passage's
// words under `hidden="until-found"`: the browser's find still reaches them, and a match
// mounts the passage it lands in. Without IntersectionObserver (a test DOM) every passage
// mounts, as before.
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import {
  createContext,
  startTransition,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { titleOf } from '../ael/title';
import type { Density } from '../document/fields';
import { ITEM_SCROLL, itemId } from './DocItem';
import { passage } from './passage';
import { relationGroups } from './relations';

/** How far past the view, in view heights, passages stay mounted. */
const AHEAD = 1;

interface PassageWindow {
  /** Watches `el` (passage or placeholder); `on` hears whether it is near the view. */
  observe(el: Element, key: string, on: (near: boolean) => void): () => void;
  /** Whether `el` is near the view now: a synchronous read, so a first paint is never blank. */
  near(el: Element): boolean;
  /** A passage's last measured height at the current column width. */
  height(key: string): number | undefined;
  /** The column's width, for estimates. */
  width(): number;
  dispose(): void;
}

/** The window; null without IntersectionObserver (every passage mounts), undefined until it exists. */
const WindowContext = createContext<PassageWindow | null | undefined>(null);
export const PassageWindowProvider = WindowContext.Provider;

/** The nearest ancestor that scrolls vertically, or null for the page itself. */
function scrollerOf(el: Element): Element | null {
  for (let ancestor = el.parentElement; ancestor !== null; ancestor = ancestor.parentElement) {
    const { overflowY } = getComputedStyle(ancestor);
    if (overflowY === 'auto' || overflowY === 'scroll') {
      return ancestor;
    }
  }
  return null;
}

/** A window over the passages under `host`; null where there is no IntersectionObserver. */
function createPassageWindow(host: Element): PassageWindow | null {
  if (typeof IntersectionObserver === 'undefined') {
    return null;
  }
  const root = scrollerOf(host);
  const listeners = new Map<Element, { key: string; on: (near: boolean) => void }>();
  const heights = new Map<string, number>();
  let width = host.clientWidth;
  const remember = (el: Element, key: string, h: number) => {
    // Only a mounted passage measures; a placeholder already says what it was.
    if (el.tagName === 'ARTICLE' && h > 0) {
      heights.set(key, h);
    }
  };
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const listener = listeners.get(entry.target);
        if (listener === undefined) {
          continue;
        }
        remember(entry.target, listener.key, entry.boundingClientRect.height);
        listener.on(entry.isIntersecting);
      }
    },
    { root, rootMargin: `${AHEAD * 100}% 0px` },
  );
  // A new column width reflows every passage: what was measured no longer holds.
  const resize = new ResizeObserver(() => {
    if (host.clientWidth === width) {
      return;
    }
    width = host.clientWidth;
    heights.clear();
  });
  resize.observe(host);
  return {
    observe(el, key, on) {
      listeners.set(el, { key, on });
      observer.observe(el);
      return () => {
        // Leaving: keep its height for the placeholder that takes its place.
        remember(el, key, el.getBoundingClientRect().height);
        observer.unobserve(el);
        listeners.delete(el);
      };
    },
    near(el) {
      const view =
        root === null ? { top: 0, bottom: window.innerHeight } : root.getBoundingClientRect();
      const reach = (view.bottom - view.top) * AHEAD;
      const rect = el.getBoundingClientRect();
      return rect.bottom >= view.top - reach && rect.top <= view.bottom + reach;
    },
    height: (key) => heights.get(key),
    width: () => width,
    dispose() {
      observer.disconnect();
      resize.disconnect();
      listeners.clear();
    },
  };
}

/** A window over `host` for as long as it is mounted. */
export function usePassageWindow(host: {
  current: Element | null;
}): PassageWindow | null | undefined {
  // Until the window exists, passages wait as placeholders: none mounts only to unmount.
  const [win, setWin] = useState<PassageWindow | null | undefined>(() =>
    typeof IntersectionObserver === 'undefined' ? null : undefined,
  );
  useLayoutEffect(() => {
    if (host.current === null) {
      return;
    }
    const passageWindow = createPassageWindow(host.current);
    setWin(passageWindow);
    return () => passageWindow?.dispose();
  }, [host]);
  return win;
}

/** Roughly how tall a passage sets at `width`, before it has ever been measured. */
export function estimateHeight(
  detail: ShowEntityDetail,
  graph: Graph,
  width: number,
  incoming: boolean,
  lead: boolean,
): number {
  const w = Math.max(240, width);
  // Inter Variable at 15px runs about 7.4px a character; lines are 24px.
  const lines = (chars: number, maxWidth: number) =>
    Math.max(1, Math.ceil((chars * 7.4) / maxWidth));
  let h = 12 + (lead ? 32 : 22) * lines(detail.entity.title.length, w);
  if (detail.entity.statement !== '') {
    h += 6 + 22 * lines(detail.entity.statement.length, w);
  }
  const groups = relationGroups(detail).filter((group) => incoming || group.dir === 'out');
  // A relation line: the verb in a 104px column (above the references when narrow).
  const narrow = w < 480;
  const room = narrow ? w : w - 116;
  for (const group of groups) {
    const refs = group.refs.slice(0, 6);
    const run = refs.reduce(
      (sum, ref) => sum + 28 + 7.4 * (graph.get(ref)?.entity.title.length ?? 12),
      0,
    );
    h += 4 + 24 * (Math.ceil(run / room) + (narrow ? 1 : 0));
  }
  if (groups.length > 0) {
    h += 10;
  }
  return Math.round(h);
}

/** Every string in a field's value, in order; named sets (error codes) by their keys too. */
function strings(value: unknown, out: string[]): void {
  if (typeof value === 'string') {
    if (value !== '') {
      out.push(value);
    }
  } else if (Array.isArray(value)) {
    for (const element of value) {
      strings(element, out);
    }
  } else if (typeof value === 'object' && value !== null) {
    for (const [key, child] of Object.entries(value)) {
      out.push(key);
      strings(child, out);
    }
  }
}

/**
 * The words a placeholder holds for find-in-page, for a passage never yet mounted: its title,
 * the fields it sets inline at this density (label and value) and its relation lines. A
 * passage that has been mounted keeps the words it showed instead.
 */
export function searchText(
  detail: ShowEntityDetail,
  graph: Graph,
  incoming: boolean,
  density: Density,
): string {
  const words = [titleOf(detail.entity).text];
  const spec: Readonly<Record<string, unknown>> = bodyOf(detail.entity.body).spec;
  const entity: Readonly<Record<string, unknown>> = detail.entity;
  for (const { field, label } of passage(detail, density).inline) {
    words.push(label);
    if (field.startsWith('body.')) {
      strings(spec[field.slice(5)], words);
    } else if (field in entity) {
      strings(entity[field], words);
    }
  }
  for (const group of relationGroups(detail)) {
    if (!incoming && group.dir === 'in') {
      continue;
    }
    const names = group.refs.map((ref) => {
      const refEntity = graph.get(ref)?.entity;
      return refEntity === undefined ? keyOf(ref) : titleOf(refEntity).text;
    });
    words.push(`${group.verb} ${names.join(' ')}`);
  }
  return words.filter((word) => word !== '').join('\n');
}

interface WindowedProps {
  detail: ShowEntityDetail;
  graph: Graph;
  /** Relation lines list incoming relations too: the placeholder's words and size follow. */
  incoming: boolean;
  /** What the passage sets inline: the placeholder holds those words. */
  density: Density;
  /** The passage leads its section: a heading-size title. */
  lead: boolean;
  /** Mounted whatever the view: the reader's place and its neighbours. */
  forced?: boolean;
  children: ReactNode;
}

/** A passage that mounts only near the view; elsewhere a placeholder of its size and words. */
export function Windowed({
  detail,
  graph,
  incoming,
  density,
  lead,
  forced = false,
  children,
}: WindowedProps) {
  const entityKey = keyOf(detail.entity.key);
  const win = useContext(WindowContext);
  const [near, setNear] = useState(false);
  const [held, setHeld] = useState<number>();
  const [shown, setShown] = useState<string>();
  const on = win === null || forced || near;
  const placeholder = useRef<HTMLDivElement>(null);
  const seek = useRef(false);
  useLayoutEffect(() => {
    if (win == null) {
      return;
    }
    const el = on ? document.getElementById(itemId(entityKey)) : placeholder.current;
    if (el === null) {
      return;
    }
    // Near the view already: mount before the first paint rather than a frame later.
    if (!on && win.near(el)) {
      setNear(true);
    }
    const stop = win.observe(el, entityKey, (next) => {
      // Focus inside keeps a passage mounted: a keyboard never loses its place.
      // A find-in-page match holds it until the browser has scrolled it into view.
      if (next) {
        seek.current = false;
      } else if (seek.current || el.contains(document.activeElement)) {
        return;
      }
      startTransition(() => {
        setNear(next);
        // Leaving: the placeholder holds the height the passage had.
        if (!next) {
          setHeld(win.height(entityKey));
          // And the words it showed, inline fields and all, for find-in-page.
          setShown(el.textContent ?? undefined);
        }
      });
    });
    if (on) {
      return stop;
    }
    // A find-in-page match in the placeholder: mount the passage it belongs to, now.
    const found = () => {
      seek.current = true;
      setNear(true);
    };
    el.addEventListener('beforematch', found);
    return () => {
      el.removeEventListener('beforematch', found);
      stop();
    };
  }, [win, on, entityKey]);
  if (on) {
    return children;
  }
  return (
    <div
      ref={(el) => {
        placeholder.current = el;
        // React types `hidden` as a boolean; until-found must be the attribute's value.
        el?.setAttribute('hidden', 'until-found');
      }}
      id={itemId(entityKey)}
      data-placeholder={entityKey}
      className={clsx('-my-1.5 overflow-hidden text-transparent', ITEM_SCROLL)}
      style={{
        height: held ?? estimateHeight(detail, graph, win?.width() ?? 0, incoming, lead),
      }}
    >
      {shown ?? searchText(detail, graph, incoming, density)}
    </div>
  );
}
