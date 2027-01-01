// Text measurement for diagram layout. Layouts never guess a width: they take a `Measure` and
// ask it. The browser measures with the type roles themselves; tests supply a deterministic
// measurer.
import { useEffect, useState } from 'react';

/** The type roles a diagram sets text in (the `t-*` utilities of the same name). */
export type TypeRole = 'strong' | 'body' | 'label' | 'mono' | 'mono-s' | 'note' | 'section';

/**
 * Advance width in CSS px of `text` set in `role`, exactly as the role's utility renders it
 * on one line. For `section` the caller passes the text as written; the measurer applies the
 * role's uppercase and tracking.
 */
export type Measure = (text: string, role: TypeRole) => number;

/** Line-box height of each role (`type.css`). */
export const LINE: Record<TypeRole, number> = {
  strong: 20,
  body: 20,
  label: 20,
  mono: 20,
  'mono-s': 16,
  note: 16,
  section: 16,
};

export const ROLE_CLASS: Record<TypeRole, string> = {
  strong: 't-strong',
  body: 't-body',
  label: 't-label',
  mono: 't-mono',
  'mono-s': 't-mono-s',
  note: 't-note',
  section: 't-section',
};

// Font shorthands of each role, used to load the faces before anything is measured.
const FONT: Record<TypeRole, string> = {
  strong: '500 13px "Inter Variable"',
  body: '400 13px "Inter Variable"',
  label: '400 12px "Inter Variable"',
  mono: '400 12px "Geist Mono"',
  'mono-s': '400 11px "Geist Mono"',
  note: '400 11px "Inter Variable"',
  section: '600 11px "Inter Variable"',
};

// Measures with a hidden span carrying the role's own utility class rather than canvas
// `measureText`: canvas ignores font-feature-settings (ss04, case) and letter-spacing
// classes, and came out up to 7px narrower than the rendered text on real labels.
function domMeasure(): Measure {
  const probe = document.createElement('span');
  probe.setAttribute('aria-hidden', 'true');
  probe.style.cssText =
    'position:absolute;left:-10000px;top:0;visibility:hidden;white-space:pre;pointer-events:none';
  document.body.append(probe);
  const cache = new Map<string, number>();
  return (text, role) => {
    const id = `${role}\u0000${text}`;
    let width = cache.get(id);
    if (width === undefined) {
      probe.className = ROLE_CLASS[role];
      probe.textContent = text;
      width = probe.getBoundingClientRect().width;
      cache.set(id, width);
    }
    return width;
  };
}

let ready: Promise<Measure> | undefined;

// `document.fonts.ready` only waits for faces something has already asked for, and a diagram
// may be the first user of Geist Mono; loading each role's face first means the probe measures
// the real glyphs instead of a fallback.
const loadMeasure = (): Promise<Measure> => {
  ready ??= Promise.all(Object.values(FONT).map((font) => document.fonts.load(font)))
    .then(() => document.fonts.ready)
    .then(domMeasure);
  return ready;
};

/** Starts loading every role's font, so a diagram that mounts later measures without waiting. */
export function warmMeasure(): void {
  if (typeof document === 'undefined' || !('fonts' in document)) {
    return;
  }
  loadMeasure().catch(() => undefined);
}

/** The browser measurer, or null until every role's font has loaded. */
export function useMeasure(): Measure | null {
  const [measure, setMeasure] = useState<Measure | null>(null);
  useEffect(() => {
    let live = true;
    void loadMeasure().then((loadedMeasure) => {
      if (live) {
        setMeasure(() => loadedMeasure);
      }
    });
    return () => {
      live = false;
    };
  }, []);
  return measure;
}
