// Moving between subjects: which search state a move keeps. No zod here, so the atlas (and the
// front page's map) can link without loading the search schemas; `search.ts` re-exports these.
import type { ShellSearch } from './search';

/**
 * What survives a move to another subject: the theme, the marks and the reading order (the
 * Explorer follows it). Each subject's own controls (revisions, strictness, context scope…) do not go along.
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
        contextScope: search.contextScope,
        snippets: search.snippets,
        packs: search.packs,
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
