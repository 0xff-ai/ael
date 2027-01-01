// Moving between subjects: which search state a move keeps. No zod here, so the atlas (and the
// front page's map) can link without loading the search schemas; `search.ts` re-exports these.
import type { UseNavigateResult } from '@tanstack/react-router';
import type { ShellSearch } from './search';

/**
 * What survives a move to another subject: the theme, the marks and the reading order (the
 * Explorer follows it). Each subject's own controls (revisions, strictness, context scope…) do not go along.
 */
export const carried = (search: ShellSearch): ShellSearch => ({
  theme: search.theme,
  marks: search.marks,
  order: search.order,
  ...(search.spec !== undefined && { spec: search.spec }),
});

/** The document at `key`: its passage scrolled to and marked, and the pane that shows it open. */
export const atDocument = (search: ShellSearch, key: string): ShellSearch => ({
  ...carried(search),
  spec: undefined,
  ...(search.view === 'read' && search.pin === true && { pin: true }),
  density: search.density,
  scope: search.view === 'read' ? search.scope : undefined,
  view: 'read',
  at: key,
});

/** The System Map with `key` selected, its own controls kept. */
export const atMap = (search: ShellSearch, key: string | undefined): ShellSearch => ({
  ...carried(search),
  ...(search.view === 'graph' && {
    scope: search.scope,
    overlays: search.overlays,
    open: search.open,
    ports: search.ports,
    spot: search.spot,
    contextScope: search.contextScope,
    snippets: search.snippets,
  }),
  view: 'graph',
  at: key,
});

/** The `.ael` source view at `key`. */
export const atSpec = (search: ShellSearch, key: string): ShellSearch => ({
  ...carried(search),
  view: 'spec',
  at: key,
});

/** Where an entity link in chrome or `.ael` source lands: the System Map, the `.ael` source, or the document. */
export type Place = 'map' | 'document' | 'spec';

const PLACE_OF_VIEW: ReadonlyMap<string | undefined, Place> = new Map([
  ['graph', 'map'],
  ['spec', 'spec'],
  ['read', 'document'],
]);

/** The place corresponding to a built-in `?view=` parameter, or `undefined` for non-place views. */
export const placeForView = (view: string | undefined): Place | undefined =>
  PLACE_OF_VIEW.get(view);

const MOVE_TO: Record<Place, (search: ShellSearch, key: string) => ShellSearch> = {
  map: atMap,
  document: atDocument,
  spec: atSpec,
};

/** The search state for focusing `key` at `place`. */
export const atPlace = (search: ShellSearch, place: Place, key: string): ShellSearch =>
  MOVE_TO[place](search, key);

/** Navigate to `key` in-place when `place` (or `atCustomPlace`) is active, else open its entity page. */
export function navigateToEntity(
  navigate: UseNavigateResult<string>,
  options: {
    ws: string;
    key: string;
    place: Place | undefined;
    parse: (prev: unknown) => ShellSearch;
    atCustomPlace?: (search: ShellSearch, key: string) => ShellSearch;
  },
): void {
  const { ws, key, place, parse, atCustomPlace } = options;
  if (atCustomPlace !== undefined) {
    void navigate({
      to: '/w/$ws',
      params: { ws },
      search: (prev: unknown) => atCustomPlace(parse(prev), key),
      resetScroll: false,
    });
    return;
  }
  if (place === undefined) {
    void navigate({
      to: '/w/$ws/e/$key',
      params: { ws, key },
      search: (prev: unknown) => carried(parse(prev)),
    });
    return;
  }
  void navigate({
    to: '/w/$ws',
    params: { ws },
    search: (prev: unknown) => atPlace(parse(prev), place, key),
    resetScroll: false,
  });
}
