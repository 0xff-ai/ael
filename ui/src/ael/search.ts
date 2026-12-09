// The single URL schema of the shell (`/w/$ws/…`), passed to TanStack Router's `validateSearch`
// (zod 4 is a Standard Schema, no adapter). The path names the subject (system, entity, file,
// change, check); search carries what every subject shares (marks, the reader's place) and
// each subject's own controls. Everything navigational lives here, never in React state. URLs
// are user input: an invalid field is dropped (or falls back to its default) rather than
// failing the route.
import { z } from 'zod';
import { DENSITIES } from '../document/fields';
import { ORDERS } from '../reading/order';
import { parseKey } from './keys';

export const THEMES = ['light', 'dark'] as const;
export type Theme = (typeof THEMES)[number];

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

/** The CLI's default `ael inspect --max-tokens`. */
export const DEFAULT_BUDGET = 2500;
const MAX_BUDGET = 20000;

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

  // System: `read` is the whole spec as one document, `graph` the atlas, `spec` the full-screen
  // `.ael` source browser; entity: `context` is what `ael inspect` gives an agent.
  view: z.enum(['read', 'context', 'graph', 'spec']).optional().catch(undefined),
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
  /** Graph: the Agent Spotlight's root entity (its context at `budget`). Absent: off. */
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

  // Entity context: `ael inspect <key> --max-tokens <budget> [--snippets]`.
  budget: z.number().int().min(0).max(MAX_BUDGET).optional().catch(undefined),
  /** Absent: snippets on. */
  snippets: flag,
  /** Show the Markdown the CLI prints instead of the rendered context or dossier. */
  raw: flag,
  /** Docked `.ael` spec pane open beside the active view. */
  spec: flag,
  /** File: the edit contract or the source. Absent: the source when a `#L` range is named. */
  tab: z.enum(['contract', 'source']).optional().catch(undefined),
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

/**
 * What survives a move to another subject: the theme, the marks and the reading order (the
 * Explorer follows it). Each subject's own controls (revisions, strictness, budget…) do not go along.
 */
export const carried = (search: ShellSearch): ShellSearch => ({
  theme: search.theme,
  marks: search.marks,
  order: search.order,
  ...(search.spec !== undefined ? { spec: search.spec } : {}),
});

/** The document at `key`: its passage scrolled to and marked. */
export const atDocument = (search: ShellSearch, key: string): ShellSearch => ({
  ...carried(search),
  density: search.density,
  scope: search.view === 'read' ? search.scope : undefined,
  view: 'read',
  at: key,
});

/** The System Map with `key` selected, its own controls kept. */
export const atMap = (search: ShellSearch, key: string | undefined): ShellSearch => ({
  ...carried(search),
  ...(search.view === 'graph'
    ? {
        scope: search.scope,
        overlays: search.overlays,
        open: search.open,
        ports: search.ports,
        spot: search.spot,
        budget: search.budget,
        snippets: search.snippets,
      }
    : {}),
  view: 'graph',
  at: key,
});

/** The `.ael` source view at `key`. */
export const atSpec = (search: ShellSearch, key: string): ShellSearch => ({
  ...carried(search),
  view: 'spec',
  at: key,
});
