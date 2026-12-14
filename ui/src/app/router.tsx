// Code-based route tree. One shell, organised by subject: the path picks the workspace and the
// subject (the system, an entity, a file, a change, the check); `shellSearch` carries the rest.
//
//   /w/$ws                 the system (`?view=read`: the whole spec as one document)
//   /w/$ws/e/$key          an entity, first and in full
//   /w/$ws/file/<path>     a file's edit contract and source
//   /w/$ws/change          a change's review dossier (`ael diff`)
//   /w/$ws/check           the check (`ael check`)
import type { QueryClient } from '@tanstack/react-query';
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  Outlet,
  redirect,
  retainSearchParams,
} from '@tanstack/react-router';
import { ApiError, graphQuery } from '../ael/api';
import { formatGithubWorkspace, GithubFetchError, resolveGithubRef } from '../ael/github';
import { registerViews, shellSearch, themeSearch } from '../ael/search';
import { warmAtlas } from '../atlas/geometry';
import { ThemeSync } from '../theme/theme';
import { findPerspective, type WorkbenchPerspective } from '../Workbench';
import { queryClient } from './queryClient';
import { Shell } from './Shell';
import {
  PageError,
  PageNotFound,
  PagePending,
  PENDING_MS,
  WorkspaceError,
  WorkspacePending,
} from './states';
import { ChangeSubject } from './subjects/Change';
import { CheckSubject } from './subjects/Check';
import { EntitySubject } from './subjects/Entity';
import { FileSubject } from './subjects/File';
import { PackSubject } from './subjects/Pack';
import { SystemSubject } from './subjects/System';

const rootRoute = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  validateSearch: themeSearch,
  // A pinned theme is a preference, not a location: it follows every navigation.
  search: { middlewares: [retainSearchParams(['theme'])] },
  component: () => (
    <>
      <ThemeSync />
      <Outlet />
    </>
  ),
});

const indexRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/',
  beforeLoad: () => {
    throw redirect({ to: '/w/$ws', params: { ws: 'self' } });
  },
});

const shellRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: 'w/$ws',
  validateSearch: shellSearch,
  // Marks annotate every subject: switching them on is a reading preference for the session.
  search: { middlewares: [retainSearchParams(['marks'])] },
  loader: ({ context, params }) => context.queryClient.ensureQueryData(graphQuery(params.ws)),
  pendingComponent: WorkspacePending,
  errorComponent: WorkspaceError,
  component: function ShellRoute() {
    const { ws } = shellRoute.useParams();
    return <Shell ws={ws} search={shellRoute.useSearch()} />;
  },
});

let activePerspectives: readonly WorkbenchPerspective[] | undefined;

const systemRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: '/',
  // A workspace opens on its System Map; every other system view names itself.
  beforeLoad: ({ params, search }) => {
    if (search.view === undefined || search.view === 'context') {
      throw redirect({ to: '/w/$ws', params, search: { ...search, view: 'graph' }, replace: true });
    }
    if (
      search.view === 'graph' ||
      findPerspective(activePerspectives, search.view)?.usesMap === true
    ) {
      warmAtlas();
    }
  },
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function System() {
    return <SystemSubject ws={systemRoute.useParams().ws} search={systemRoute.useSearch()} />;
  },
});

const entityRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: 'e/$key',
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function Entity() {
    const { ws, key } = entityRoute.useParams();
    return <EntitySubject ws={ws} entityKey={key} search={entityRoute.useSearch()} />;
  },
});

const fileRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: 'file/$',
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function File() {
    const { ws, _splat } = fileRoute.useParams();
    return <FileSubject ws={ws} path={_splat ?? ''} search={fileRoute.useSearch()} />;
  },
});

const packRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: 'pack/$pack',
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function Pack() {
    const { ws, pack } = packRoute.useParams();
    return <PackSubject ws={ws} pack={pack} search={packRoute.useSearch()} />;
  },
});

const changeRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: 'change',
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function Change() {
    return <ChangeSubject ws={changeRoute.useParams().ws} search={changeRoute.useSearch()} />;
  },
});

const checkRoute = createRoute({
  getParentRoute: () => shellRoute,
  path: 'check',
  pendingComponent: PagePending,
  errorComponent: PageError,
  component: function Check() {
    return <CheckSubject ws={checkRoute.useParams().ws} search={checkRoute.useSearch()} />;
  },
});

async function redirectGithubRepo(owner: string, repo: string, splat?: string): Promise<never> {
  let ref = 'HEAD';
  if (splat !== undefined && splat !== '') {
    if (!splat.startsWith('@')) {
      throw new ApiError(400, 'invalid_repository', 'Invalid GitHub repository URL.');
    }
    ref = splat.slice(1);
  }
  try {
    const commit = await resolveGithubRef(owner, repo, ref);
    throw redirect({ to: '/w/$ws', params: { ws: formatGithubWorkspace(commit) }, replace: true });
  } catch (error: unknown) {
    if (error instanceof GithubFetchError) {
      throw new ApiError(error.status, error.code, error.message);
    }
    throw error;
  }
}

const githubRepoRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: 'gh/$owner/$repo',
  loader: ({ params }) => redirectGithubRepo(params.owner, params.repo),
  pendingComponent: WorkspacePending,
  errorComponent: WorkspaceError,
});

const githubRepoRefRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: 'gh/$owner/$repo/$',
  loader: ({ params }) => redirectGithubRepo(params.owner, params.repo, params._splat),
  pendingComponent: WorkspacePending,
  errorComponent: WorkspaceError,
});

const routeTree = rootRoute.addChildren([
  indexRoute,
  githubRepoRoute,
  githubRepoRefRoute,
  shellRoute.addChildren([systemRoute, entityRoute, fileRoute, packRoute, changeRoute, checkRoute]),
]);

export function createWorkbenchRouter(options?: {
  perspectives?: readonly WorkbenchPerspective[];
  basepath?: string;
}) {
  activePerspectives = options?.perspectives;
  registerViews(options?.perspectives?.map((p) => p.id) ?? []);
  return createRouter({
    routeTree,
    basepath: options?.basepath ?? import.meta.env.BASE_URL,
    context: { queryClient },
    defaultPreload: 'intent',
    defaultPendingMs: PENDING_MS,
    defaultNotFoundComponent: PageNotFound,
    scrollRestoration: true,
    // The workspace scrolls in its own column (the shell's), not the window.
    scrollToTopSelectors: ['#page'],
  });
}

export const router = createWorkbenchRouter();

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router;
  }
}
