// The single URL schema of the shell (`/w/$ws/…`), passed to TanStack Router's `validateSearch`
// (zod 4 is a Standard Schema, no adapter). The path names the subject (system, entity, file,
// change, check); search carries what every subject shares (marks, the reader's place) and
// each subject's own controls. Everything navigational lives here, never in React state. URLs
// are user input: an invalid field is dropped (or falls back to its default) rather than
// failing the route.

import { z } from 'zod';
import { THEMES, type Theme } from '../theme/theme';
import { parseKey } from './keys';
import { ContextScope } from './schema';

export { THEMES, type Theme };

export const DENSITIES = ['headline', 'prose', 'full'] as const;
export type Density = (typeof DENSITIES)[number];

/** `layer` stays the id (and the URL's default, never written); only the label says facet. */
export const ORDERS = ['layer', 'component', 'file'] as const;
export type Order = (typeof ORDERS)[number];

/** Annotations every subject can show. They mark what is on screen and never filter it. */
export const MARKS = ['health', 'diff', 'locked'] as const;
export type Mark = (typeof MARKS)[number];

export const MARK_LABEL: Record<Mark, string> = {
  health: 'Health',
  diff: 'Diff',
  locked: 'Locked',
};

/** Graph overlays: what the atlas draws over its topology. They never move a node. */
export const OVERLAYS = ['boundaries', 'flows', 'trust'] as const;
export type Overlay = (typeof OVERLAYS)[number];

export const OVERLAY_LABEL: Record<Overlay, string> = {
  boundaries: 'Boundaries',
  flows: 'Flows',
  trust: 'Trust',
};

/** Overlays on when the URL names none. */
const DEFAULT_OVERLAYS: ReadonlySet<Overlay> = new Set(['flows']);

const entityKey = z.string().refine((s) => parseKey(s) !== null);
/** Comma-separated entity keys (`all` and `none` stand for themselves). */
const keyList = z
  .string()
  .max(2000)
  .refine((s) => s === 'all' || s === 'none' || s.split(',').every((k) => parseKey(k) !== null));
/** Same grammar the server accepts for `diff` and `check --base` revisions. */
const revision = z
  .string()
  .regex(/^[A-Za-z0-9_.\-~^/]{1,80}$/)
  .refine((s) => !s.startsWith('-'));
const flag = z.boolean().optional().catch(undefined);

const BUILT_IN_VIEWS = new Set(['graph', 'overview', 'read', 'context', 'spec']);
const customViews = new Set<string>();

/** Register custom perspective `?view=<id>` values accepted by `shellSearch`. */
export function registerViews(ids: readonly string[]): void {
  customViews.clear();
  for (const id of ids) customViews.add(id);
}

export const themeSearch = z.object({
  theme: z.enum(THEMES).optional().catch(undefined),
});

export const shellSearch = themeSearch.extend({
  /** Comma-separated `Mark`s; unknown names are ignored. */
  marks: z
    .string()
    .regex(/^[a-z,]{1,40}$/)
    .optional()
    .catch(undefined),
  /**
   * Where the reader is: the passage the document scrolls to and marks, the node the System Map
   * selects. The two views share it, so switching between them keeps the place.
   */
  at: entityKey.optional().catch(undefined),

  // System: `graph` the atlas (where `/w/$ws` lands), `overview` the verdict and the system's
  // parts, `read` the whole spec as one document, `spec` the full-screen `.ael` source browser;
  // entity: `context` is what `ael inspect` gives an agent.
  view: z
    .string()
    .refine((v) => BUILT_IN_VIEWS.has(v) || customViews.has(v))
    .optional()
    .catch(undefined),
  /** Monograph order. Absent: by layer. */
  order: z.enum(ORDERS).optional().catch(undefined),
  /** Monograph and graph scope: one component and what it owns. */
  scope: entityKey.optional().catch(undefined),
  /** Graph overlays, comma-separated; `none` for none. Absent: `DEFAULT_OVERLAYS`. */
  overlays: z
    .string()
    .regex(/^[a-z,]{1,40}$/)
    .optional()
    .catch(undefined),
  /**
   * Graph: the containers drawn open, comma-separated (`all`: every one, `none`: none). Absent:
   * the default, which opens a primary root holding most of the system.
   */
  open: keyList.optional().catch(undefined),
  /** Graph: interfaces drawn (`true`) or left out (`false`). Absent: as many as stay legible. */
  ports: flag,
  /** Graph: the Agent Spotlight's root entity. Absent: off. */
  spot: entityKey.optional().catch(undefined),
  /** Monograph density. Absent: prose. */
  density: z.enum(DENSITIES).optional().catch(undefined),

  // Change: absent `base` is HEAD, absent `head` the worktree.
  base: revision.optional().catch(undefined),
  head: revision.optional().catch(undefined),

  // Check (`base` above is its base).
  strict: flag,
  /** DiagnosticList filter: one rule id. */
  rule: z
    .string()
    .regex(/^[a-z0-9_./-]{1,80}$/)
    .optional()
    .catch(undefined),

  contextScope: ContextScope.optional().catch(undefined),
  /** Absent: snippets on. */
  snippets: flag,
  /** Show the Markdown the CLI prints instead of the rendered context or dossier. */
  raw: flag,
  /** Docked `.ael` spec pane open beside the active view. */
  spec: flag,
  /** File: the edit contract or the source. Absent: the source when a `#L` range is named. */
  tab: z.enum(['contract', 'source']).optional().catch(undefined),

  // Packs. A record's key is `pack:id`, or for an id-less record `pack:schema@target[#n]`.
  /** The pack record inspected beside the subject (the docked pane, or a sheet on a phone). */
  rec: z
    .string()
    .regex(/^[\w.:@#-]{1,200}$/)
    .optional()
    .catch(undefined),
  /** A pack table's query: `key=value` terms and free text. */
  q: z.string().max(400).optional().catch(undefined),
  /** A pack table's view preset (a compiled view's name, `work.ready`). Absent: every record. */
  preset: z
    .string()
    .regex(/^[\w.-]{1,80}$/)
    .optional()
    .catch(undefined),
  /** A pack table's grouping field; `none` for flat. Absent: the pack's own grouping. */
  group: z
    .string()
    .regex(/^[\w.-]{1,80}$/)
    .optional()
    .catch(undefined),
  /** Graph: the packs whose records the map shows, comma-separated. Absent: none. */
  packs: z
    .string()
    .regex(/^[\w.,-]{1,200}$/)
    .optional()
    .catch(undefined),
});

export type ShellSearch = z.output<typeof shellSearch>;

/** The marks switched on, in `MARKS` order. */
export function marksOf(search: Pick<ShellSearch, 'marks'>): ReadonlySet<Mark> {
  const named = new Set((search.marks ?? '').split(','));
  return new Set(MARKS.filter((m) => named.has(m)));
}

/** `search` with `mark` switched on or off. */
export function withMark(search: ShellSearch, mark: Mark, on: boolean): ShellSearch {
  const marks = new Set(marksOf(search));
  if (on) marks.add(mark);
  else marks.delete(mark);
  const next = MARKS.filter((m) => marks.has(m)).join(',');
  return { ...search, marks: next === '' ? undefined : next };
}

/** The graph overlays switched on, in `OVERLAYS` order. */
export function overlaysOf(search: Pick<ShellSearch, 'overlays'>): ReadonlySet<Overlay> {
  if (search.overlays === undefined) return DEFAULT_OVERLAYS;
  const named = new Set(search.overlays.split(','));
  return new Set(OVERLAYS.filter((o) => named.has(o)));
}

/** `search` with `overlay` switched on or off; the default set leaves the URL bare. */
export function withOverlay(search: ShellSearch, overlay: Overlay, on: boolean): ShellSearch {
  const set = new Set(overlaysOf(search));
  if (on) set.add(overlay);
  else set.delete(overlay);
  const next = OVERLAYS.filter((o) => set.has(o));
  const same = next.length === DEFAULT_OVERLAYS.size && next.every((o) => DEFAULT_OVERLAYS.has(o));
  return { ...search, overlays: same ? undefined : next.length === 0 ? 'none' : next.join(',') };
}

export { atDocument, atMap, atSpec, carried } from './moves';

/** The packs the map shows. */
export function packsOn(search: Pick<ShellSearch, 'packs'>): ReadonlySet<string> {
  return new Set((search.packs ?? '').split(',').filter((p) => p !== ''));
}
