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
  it('links an exact path with brackets to its file route', () => {
    const html = render('app/[id]/page.tsx');
    expect(html).toMatch(/^<a /);
    expect(html).toContain('href="/w/self/file/app/[id]/page.tsx"');
    const spaced = render('app/my page.tsx');
    expect(spaced).toContain('href="/w/self/file/app/my%20page.tsx"');
  });

  it('searches for a pattern with wildcards, and links one without', () => {
    expect(render('app/[ab]/*.tsx', true)).toMatch(/^<button /);
    const exact = render('app/layout.tsx', true);
    expect(exact).toMatch(/^<a /);
    expect(exact).toContain('href="/w/self/file/app/layout.tsx"');
  });
});
