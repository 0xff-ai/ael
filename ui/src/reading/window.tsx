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
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { titleOf } from '../ael/title';
import type { Density } from '../document/fields';
import { refText } from '../document/references';
import { ITEM_SCROLL, itemId } from './DocItem';
import type { Field } from './passage';
import { passage, RAIL_FIELDS } from './passage';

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

/** Fields that hold texts under names (error codes, alternatives): the names are set too. */
const NAMED: ReadonlySet<string> = new Set(['errors', 'rejected_alternatives']);

/** Every text in a field's value, in order. A reference in it says what it adds, not its key. */
function textsIn(value: unknown, named: boolean): string[] {
  if (typeof value === 'string') {
    return value === '' ? [] : [value];
  }
  if (Array.isArray(value)) {
    return value.flatMap((element) => textsIn(element, named));
  }
  if (typeof value !== 'object' || value === null) {
    return [];
  }
  const reference = 'kind' in value && 'id' in value;
  return Object.entries(value).flatMap(([name, child]) =>
    reference && (name === 'kind' || name === 'id')
      ? []
      : [...(named ? [name] : []), ...textsIn(child, named)],
  );
}

/** What a field of `detail` sets: its texts, then the entities it points at. */
function contentOf(detail: ShowEntityDetail, field: Field): { texts: string[]; keys: EntityKey[] } {
  const { entity, impl_binding: impl, security_binding: trust } = detail;
  const keys = field.group?.refs ?? [];
  const [head = '', name = ''] = field.id.split('.');
  switch (head) {
    case 'description':
    case 'rationale':
      return { texts: textsIn(entity[head], false), keys };
    case 'body': {
      const spec: Readonly<Record<string, unknown>> = bodyOf(entity.body).spec;
      return { texts: textsIn(spec[name], NAMED.has(name)), keys };
    }
    case 'extra':
      return { texts: textsIn(entity.extra, true), keys };
    case 'code':
      return { texts: (impl?.code ?? []).map(refText), keys };
    case 'verifiers':
      return { texts: (impl?.verifiers ?? []).map(refText), keys };
    case 'gaps':
      return { texts: (impl?.gaps ?? []).map((gap) => gap.reason), keys };
    case 'trust':
      return { texts: textsIn({ ...trust, sanitizes: undefined }[name], false), keys };
    default:
      return { texts: [], keys };
  }
}

/** What a character runs to, and a line's height, in each role the text sets. */
const TYPE = {
  lead: { ch: 12.4, line: 32 },
  title: { ch: 7.8, line: 22 },
  text: { ch: 6.6, line: 20 },
} as const;
/** An entry's own padding: 6 above and below its title, 6 below its body. */
const PADDING = 18;
/** Between rows, a label's lane, a kind's lane, a reference's line and its icon and gap. */
const ROW = { gap: 6, label: 96, kind: 86, ref: 24, icon: 31 };
/** A state's rail, a symbol over its file, the folded history. */
const BLOCK = { rail: 130, target: 42, history: 28 };

const heightOf = (chars: number, width: number, { ch, line }: { ch: number; line: number }) =>
  line * Math.max(1, Math.ceil((chars * ch) / width));

/** Roughly how tall a field's row sets in a column `width` wide. */
function rowHeight(detail: ShowEntityDetail, graph: Graph, field: Field, width: number): number {
  const beside = width >= 480;
  const room = beside ? width - ROW.label : width;
  const { texts, keys } = contentOf(detail, field);
  const target = field.id === 'code' || field.id === 'verifiers';
  const kinds = Map.groupBy(keys, (key) => key.kind);
  const references = [...kinds.values()].reduce((sum, ends) => {
    const run = ends.reduce(
      (length, end) => length + ROW.icon + 7.2 * (graph.get(end)?.entity.title.length ?? 12),
      0,
    );
    return sum + ROW.ref * Math.ceil(run / Math.max(120, room - ROW.kind));
  }, 0);
  const words = target
    ? BLOCK.target * texts.length
    : texts.reduce((sum, text) => sum + ROW.gap + heightOf(text.length, room, TYPE.text), 0);
  const value = field.id === 'history' ? BLOCK.history : references + words;
  return ROW.gap + (beside ? 0 : TYPE.text.line) + Math.max(22, value);
}

/**
 * Roughly how tall `detail` sets in a column `width` wide at `density`, before it has ever been
 * measured: what a jump over it, and the scrollbar, go by.
 */
export function estimateHeight(
  detail: ShowEntityDetail,
  graph: Graph,
  density: Density,
  width: number,
  lead: boolean,
): number {
  const w = Math.max(240, width);
  const { title, statement } = detail.entity;
  const text = passage(detail, density);
  const rail = density === 'full' && w >= 600;
  const drawn = rail ? text.filter(({ id }) => RAIL_FIELDS.has(id)) : [];
  return Math.round(
    PADDING +
      heightOf(title.length, w, lead ? TYPE.lead : TYPE.title) +
      (statement === '' ? 0 : heightOf(statement.length, w, TYPE.text)) +
      (drawn.length === 0 ? 0 : BLOCK.rail) +
      text
        .filter((field) => !drawn.includes(field))
        .reduce((sum, field) => sum + rowHeight(detail, graph, field, w), 0),
  );
}

/**
 * The words a placeholder holds for find-in-page, for a passage never yet mounted: its title and
 * statement, then each field the text writes at this density, label and content. A passage that has
 * been mounted keeps the words it showed instead.
 */
export function searchText(detail: ShowEntityDetail, graph: Graph, density: Density): string {
  const nameOf = (key: EntityKey) => {
    const entity = graph.get(key)?.entity;
    return entity === undefined ? keyOf(key) : titleOf(entity).text;
  };
  const rows = passage(detail, density).map((field) => {
    const { texts, keys } = contentOf(detail, field);
    return [field.label, ...texts, ...keys.map(nameOf)].join(' ');
  });
  return [titleOf(detail.entity).text, detail.entity.statement, ...rows]
    .filter((line) => line !== '')
    .join('\n');
}

interface WindowedProps {
  detail: ShowEntityDetail;
  graph: Graph;
  /** What the text writes: the placeholder's words and size follow. */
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
        height: held ?? estimateHeight(detail, graph, density, win?.width() ?? 0, lead),
      }}
    >
      {shown ?? searchText(detail, graph, density)}
    </div>
  );
}
