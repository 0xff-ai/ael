// Embeddable AEL Workbench host and Perspective plugin contract.
import { QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import { createContext, useContext, useMemo } from 'react';
import type { ShellSearch } from './ael/search';
import { carried } from './ael/search';
import { queryClient } from './app/queryClient';
import { createWorkbenchRouter } from './app/router';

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

const PerspectivesContext = createContext<readonly WorkbenchPerspective[]>([]);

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
    ...(keepMap
      ? {
          scope: search.scope,
          overlays: search.overlays,
          open: search.open,
          ports: search.ports,
          spot: search.spot,
          contextScope: search.contextScope,
          snippets: search.snippets,
        }
      : {}),
    view: perspective.id,
    ...(key !== undefined ? { at: key } : {}),
  };
}

export function Workbench({
  perspectives = [],
  basepath,
}: {
  perspectives?: readonly WorkbenchPerspective[];
  basepath?: string;
}) {
  const router = useMemo(
    () => createWorkbenchRouter({ perspectives, basepath }),
    [perspectives, basepath],
  );
  return (
    <PerspectivesContext.Provider value={perspectives}>
      <QueryClientProvider client={queryClient}>
        <RouterProvider router={router} />
      </QueryClientProvider>
    </PerspectivesContext.Provider>
  );
}
