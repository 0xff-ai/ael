// Embeddable AEL Workbench host.
import { QueryClientProvider } from '@tanstack/react-query';
import { RouterProvider } from '@tanstack/react-router';
import { useMemo } from 'react';
import type { WorkbenchPerspective } from './app/perspective';
import { PerspectivesContext } from './app/perspective';
import { queryClient } from './app/queryClient';
import { createWorkbenchRouter } from './app/router';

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
