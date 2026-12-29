// The contract of a custom Workbench perspective, and how the app reads the registered ones.
import type { ReactNode } from 'react';
import { createContext, useContext } from 'react';
import type { ShellSearch } from '../ael/search';
import { carried } from '../ael/search';

export interface WorkbenchPerspective {
  /** URL `?view=<id>` value (distinct from built-in views: graph, overview, read, context, spec). */
  id: string;
  /** Tab label shown in the Perspectives bar. */
  label: string;
  /** Optional icon rendered before the label in the Perspectives bar. */
  icon?: ReactNode;
  /** True when the perspective embeds or drives the System Map (full-bleed layout, warms ELK). */
  usesMap?: boolean;
  /** Optional action button label shown in the docked entity summary card. */
  entityActionLabel?: string;
  /** Render the perspective body inside `/w/$ws?view=<id>`. */
  render: (props: { ws: string; search: ShellSearch }) => ReactNode;
}

/** The custom perspectives of the enclosing `Workbench`. */
export const PerspectivesContext = createContext<readonly WorkbenchPerspective[]>([]);

export const useWorkbenchPerspectives = (): readonly WorkbenchPerspective[] =>
  useContext(PerspectivesContext);

export const findPerspective = (
  perspectives: readonly WorkbenchPerspective[] | undefined,
  view: string | undefined,
): WorkbenchPerspective | undefined =>
  view === undefined ? undefined : perspectives?.find((p) => p.id === view);

/** Type-checked helper for declaring a custom Workbench perspective. */
export const definePerspective = (perspective: WorkbenchPerspective): WorkbenchPerspective =>
  perspective;

/** Build the URL search state for navigating to a custom perspective, optionally focused at `key`. */
export function atPerspective(
  search: ShellSearch,
  perspective: Pick<WorkbenchPerspective, 'id' | 'usesMap'>,
  key?: string,
  fromMapView = false,
): ShellSearch {
  const keepMap =
    perspective.usesMap === true &&
    (fromMapView || search.view === 'graph' || search.view === perspective.id);
  return {
    ...carried(search),
    ...(keepMap && {
      scope: search.scope,
      overlays: search.overlays,
      open: search.open,
      ports: search.ports,
      spot: search.spot,
      contextScope: search.contextScope,
      snippets: search.snippets,
    }),
    view: perspective.id,
    at: key,
  };
}
