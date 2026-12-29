import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterContextProvider,
} from '@tanstack/react-router';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { buildGraph } from '../ael/graph';
import { FileLink } from './FileLink';
import { WorkspaceScope } from './scope';

const router = createRouter({
  routeTree: createRootRoute(),
  history: createMemoryHistory({ initialEntries: ['/'] }),
});
const graph = buildGraph({ view: 'query', query: '', matches: [] });

const render = (path: string, pattern?: boolean) =>
  renderToStaticMarkup(
    <RouterContextProvider router={router}>
      <WorkspaceScope ws="self" graph={graph} links="workbench" onJump={() => {}}>
        <FileLink path={path} pattern={pattern} />
      </WorkspaceScope>
    </RouterContextProvider>,
  );

describe('FileLink', () => {
  it('links an exact path with brackets to its page', () => {
    expect(render('app/[id]/page.tsx')).toMatch(/^<a /);
  });

  it('searches for a pattern with wildcards, and links one without', () => {
    expect(render('app/[ab]/*.tsx', true)).toMatch(/^<button /);
    expect(render('app/layout.tsx', true)).toMatch(/^<a /);
  });
});
