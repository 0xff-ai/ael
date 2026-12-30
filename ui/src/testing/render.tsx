// Renders a component in Chromium for the tests in `*.browser.test.tsx`.
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterContextProvider,
} from '@tanstack/react-router';
import type { ReactNode } from 'react';
import type { Locator } from 'vitest/browser';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-react';
import { buildGraph } from '../ael/graph';
import type { Scope } from '../atoms/scope';
import { WorkspaceScope } from '../atoms/scope';

/** Render `children` in the `self` workspace. Returns a locator for this render alone. */
export async function renderInWorkspace(
  children: ReactNode,
  {
    graph = buildGraph({ view: 'query', query: '', matches: [] }),
    links = 'inert',
    onJump,
  }: Partial<Omit<Scope, 'ws'>> = {},
): Promise<Locator> {
  const router = createRouter({
    routeTree: createRootRoute(),
    history: createMemoryHistory({ initialEntries: ['/'] }),
  });
  const { container } = await render(
    <RouterContextProvider router={router}>
      <QueryClientProvider client={new QueryClient()}>
        <WorkspaceScope ws="self" graph={graph} links={links} onJump={onJump}>
          {children}
        </WorkspaceScope>
      </QueryClientProvider>
    </RouterContextProvider>,
  );
  return page.elementLocator(container);
}
