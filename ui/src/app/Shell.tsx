// The shell: one frame for every subject. The top bar, and under it the perspectives (the
// subjects by name). From 1024, the sidemap's column and the Explorer, always there and level
// with the workspace, the Explorer's edge a sash that drags its width. Right of them the
// workspace: one view, whole and scrolling on its own (the System Map full-bleed, the document, a
// page), and the docked pane. Below 1024 the Explorer is a drawer. `frame.ts` decides what shows.
// Chrome components take data and callbacks; this file owns fetching and navigation.
//
// The Explorer, the sidemap and Jump take the reader to an entity where they are looking: on the
// System Map they select it, anywhere else the document scrolls to its passage (`at`).
import { useQuery } from '@tanstack/react-query';
import { Outlet, useLocation, useNavigate, useParams } from '@tanstack/react-router';
import type { CSSProperties } from 'react';
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { match, P } from 'ts-pattern';
import {
  checkQuery,
  gitQuery,
  mapQuery,
  useGraph,
  workspaceChoices,
  workspacesQuery,
} from '../ael/api';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import type { Mark, Place, ShellSearch } from '../ael/search';
import {
  carried,
  marksOf,
  navigateToEntity,
  placeForView,
  shellSearch,
  withMark,
} from '../ael/search';
import { ErrorMessage, WorkspaceScope } from '../atoms';
import { CompileErrorsBanner } from '../chrome/CompileErrorsBanner';
import type { Subject } from '../chrome/Explorer';
import { Explorer } from '../chrome/Explorer';
import { Jump } from '../chrome/Jump';
import { PERSPECTIVES, Perspectives } from '../chrome/Perspectives';
import { Sheet } from '../chrome/Sheet';
import { Sidemap } from '../chrome/Sidemap';
import { SpecPane } from '../chrome/SpecPane';
import { TopBar } from '../chrome/TopBar';
import { SectionsProvider, sections } from '../document';
import { itemId } from '../reading/DocItem';
import type { Section } from '../reading/order';
import { DEFAULT_ORDER, entitiesOf, orderDocument } from '../reading/order';
import { useCoarse } from '../theme/media';
import { ShellLayoutProvider } from './document';
import { DOCUMENT_BAR, MAIN_WIDTH, oneColumn, SIDEMAP, shellLayout } from './frame';
import { useEntitiesInView } from './inView';
import { useKeptPlace } from './keptPlace';
import { useShellKeys } from './keyboard';
import { MarksProvider, useMarkData } from './marks';
import { Panes } from './Panes';
import { atPerspective, findPerspective, useWorkbenchPerspectives } from './perspective';
import { workbenchSections } from './sections';
import { EntityInspector } from './subjects/EntityView';

const subscribeResize = (onChange: () => void) => {
  window.addEventListener('resize', onChange);
  return () => window.removeEventListener('resize', onChange);
};
const useViewportWidth = () => useSyncExternalStore(subscribeResize, () => window.innerWidth);

/** Sections flattened to their entity runs: the sidemap's rows and gaps. */
function runsOf(sectionList: readonly Section[]): ShowEntityDetail[][] {
  return sectionList.flatMap((section) => {
    const own = [...(section.lead === undefined ? [] : [section.lead]), ...section.items];
    return [...(own.length > 0 ? [own] : []), ...runsOf(section.sections)];
  });
}

/** The shell keys' `along`: `'page'` while a page is open, `'place'` in a place view, else none. */
function alongOf(pageKey: string | undefined, inPlaceView: boolean): 'page' | 'place' | undefined {
  if (pageKey !== undefined) {
    return 'page';
  }
  return inPlaceView ? 'place' : undefined;
}

function useSubject(ws: string, search: ShellSearch, extraIds: ReadonlySet<string>): Subject {
  const params = useParams({ strict: false }) as { key?: string; _splat?: string };
  const pathname = useLocation({ select: (l) => l.pathname });
  const base = `/w/${encodeURIComponent(ws)}`;
  const rest = pathname.startsWith(base) ? pathname.slice(base.length) : pathname;
  const isView =
    search.view === 'read' ||
    search.view === 'graph' ||
    search.view === 'spec' ||
    (search.view !== undefined && extraIds.has(search.view));
  return match({ rest, key: params.key })
    .returnType<Subject>()
    .with({ rest: P.string.startsWith('/e/'), key: P.string }, ({ key }) => ({
      kind: 'entity',
      key,
    }))
    .with({ rest: P.string.startsWith('/file/') }, () => ({
      kind: 'file',
      path: params._splat ?? '',
    }))
    .with({ rest: '/change' }, () => ({ kind: 'change' }))
    .with({ rest: '/check' }, () => ({ kind: 'check' }))
    .otherwise(() => ({ kind: 'system', view: (isView && search.view) || 'overview' }));
}

/** What the shell's subject shows, and where the reader is in it. */
function useReader(ws: string, search: ShellSearch) {
  const extraPerspectives = useWorkbenchPerspectives();
  const extraIds = useMemo(() => new Set(extraPerspectives.map((p) => p.id)), [extraPerspectives]);
  const subject = useSubject(ws, search, extraIds);
  const view = subject.kind === 'system' ? subject.view : undefined;
  const perspective = findPerspective(extraPerspectives, view);
  const mapView = view === 'graph' || perspective?.usesMap === true;
  const documentView = view === 'read';
  const specView = view === 'spec';
  const pageKey = subject.kind === 'entity' ? subject.key : undefined;
  const inPlaceView = mapView || documentView || specView;
  /** Where the Explorer, the sidemap and Jump take the reader. */
  const place: Place =
    (view === undefined ? undefined : placeForView(view)) ?? (mapView ? 'map' : 'document');
  return {
    subject,
    perspective,
    mapView,
    documentView,
    specView,
    place,
    // The entity the reader is at: the page's, else the one the document, map, or `.ael` view is at.
    current: pageKey ?? (inPlaceView || perspective !== undefined ? search.at : undefined),
    along: alongOf(pageKey, inPlaceView),
  };
}

/** The workspace's check, which waits for the overview's first paint when that is what opens. */
function useDeferredCheck(ws: string, overview: boolean) {
  const map = useQuery(mapQuery(ws));
  const ready = !overview || !map.isPending;
  const [paintedWorkspace, setPaintedWorkspace] = useState<string>();
  useEffect(() => {
    if (!ready) {
      return;
    }
    // Let the browser paint the overview before starting source analysis.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => setPaintedWorkspace(ws));
    });
    return () => cancelAnimationFrame(frame);
  }, [ready, ws]);
  return useQuery({ ...checkQuery(ws), enabled: ready && paintedWorkspace === ws });
}

/** Changes the search params where the reader is: the place (a file's `#L` lines) stays. */
function useSearchInPlace(): (
  patch: (prev: ShellSearch) => ShellSearch,
  options?: { replace: boolean },
) => void {
  const navigate = useNavigate();
  return (patch, options) =>
    void navigate({
      to: '.',
      search: (prev) => patch(shellSearch.parse(prev)),
      ...options,
      hash: true,
      hashScrollIntoView: false,
      resetScroll: false,
    });
}

/** The document's pin on the docked pane. */
const pinOf = (search: ShellSearch, setInPlace: ReturnType<typeof useSearchInPlace>) => ({
  on: search.pin === true,
  // Not a step to go back over.
  toggle: () =>
    setInPlace((prev) => ({ ...prev, pin: prev.pin === true ? undefined : true }), {
      replace: true,
    }),
});

const keep = (prev: unknown) => carried(shellSearch.parse(prev));

/** The room under the top bar and the perspectives. */
const PAGE_HEIGHT = `calc(100dvh - ${40 + PERSPECTIVES}px)`;

/**
 * What the page's text measures by: its height, and where the text starts under a bar `bar` high
 * that stays at its top, which is where jumps land and the scroll fade begins.
 */
const pageStyle = (bar: number): CSSProperties =>
  ({
    '--page-height': PAGE_HEIGHT,
    '--page-top': `${bar}px`,
    '--fade-offset': `${bar}px`,
  }) as CSSProperties;

type JumpState = { open: false } | { open: true; query?: string };

export function Shell({ ws, search }: { ws: string; search: ShellSearch }) {
  const graph = useGraph(ws);
  const navigate = useNavigate();
  const setInPlace = useSearchInPlace();
  const { subject, perspective, mapView, documentView, specView, place, current, along } =
    useReader(ws, search);
  const order = search.order ?? DEFAULT_ORDER;
  const ordered = useMemo(() => orderDocument(graph, order), [graph, order]);
  const sequence = useMemo(() => entitiesOf(ordered).map((d) => keyOf(d.entity.key)), [ordered]);
  const runs = useMemo(() => runsOf(ordered), [ordered]);
  const [jump, setJump] = useState<JumpState>({ open: false });
  const [drawer, setDrawer] = useState(false);
  // The workspace's column, which scrolls it. In state: what watches it follows it as it remounts.
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const coarse = useCoarse();
  const barred = documentView || (subject.kind === 'entity' && search.view !== 'context');
  const bar = barred ? DOCUMENT_BAR[coarse ? 'coarse' : 'fine'] : 0;
  const inView = useEntitiesInView(scroller, bar);
  const viewport = useViewportWidth();
  const layout = shellLayout({ viewport });
  const single = oneColumn(layout);
  const compact = layout.topBar === 'compact';
  const marks = useMarkData(ws, graph, search);
  const specOpen = !single && !specView && subject.kind !== 'file' && search.spec !== false;

  /** Takes the reader to `key` where they are looking (see `place`). */
  const show = (key: string) =>
    navigateToEntity(navigate, {
      ws,
      key,
      place,
      parse: (prev) => shellSearch.parse(prev),
      atCustomPlace:
        perspective === undefined
          ? undefined
          : (parsed, k) => atPerspective(parsed, perspective, k, mapView),
    });
  const openJump = () => setJump({ open: true });
  useShellKeys({
    ws,
    sequence,
    current,
    along,
    onPlace: show,
    openJump,
    toggleExplorer: single ? () => setDrawer((d) => !d) : undefined,
    toggleSpec: () => setInPlace((prev) => ({ ...prev, spec: specOpen ? false : undefined })),
  });

  // Space and the page keys scroll the workspace, the window having nothing to scroll: wherever
  // the reader lands it takes the focus, unless something else holds it.
  const href = useLocation({ select: (l) => l.pathname });
  useEffect(() => {
    void href;
    const held = document.activeElement;
    if (held !== null && held !== document.body) {
      return;
    }
    scroller?.focus({ preventScroll: true });
  }, [scroller, href]);
  const { width: pageWidth, onPointerDown } = useKeptPlace(scroller, bar);

  // The served workspaces, plus the pinned GitHub workspace this route compiles in the browser.
  const listed = useQuery(workspacesQuery()).data?.workspaces;
  const workspaces = useMemo(() => workspaceChoices(listed ?? [], ws), [listed, ws]);
  const git = useQuery(gitQuery(ws)).data;
  const overview = subject.kind === 'system' && subject.view === 'overview';
  const { data: check, error: checkError } = useDeferredCheck(ws, overview);

  const marksSwitch = {
    on: marksOf(search),
    onToggle: (mark: Mark, on: boolean) => setInPlace((prev) => withMark(prev, mark, on)),
  };
  /** A sidemap row: in the document its passage scrolls into view; elsewhere, the document there. */
  const onMap = (key: string, { scrub }: { scrub: boolean }) => {
    const passage = documentView ? document.getElementById(itemId(key)) : null;
    if (passage !== null) {
      const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
      passage.scrollIntoView({ block: 'start', behavior: scrub || still ? 'instant' : 'smooth' });
      return;
    }
    if (!scrub) {
      show(key);
    }
  };
  const explorer = (closeDrawer?: () => void) => (
    <Explorer
      graph={graph}
      order={order}
      current={current}
      currentFile={subject.kind === 'file' ? subject.path : undefined}
      place={place}
      marks={marks}
      onOrder={(next) =>
        setInPlace((prev) => ({ ...prev, order: next === DEFAULT_ORDER ? undefined : next }))
      }
      onFollow={closeDrawer}
      onClose={closeDrawer}
      marksSwitch={compact ? marksSwitch : undefined}
    />
  );
  // Pages of their own say themselves that the check failed.
  const showsCheckError =
    check === undefined && !overview && subject.kind !== 'check' && subject.kind !== 'change';
  const workspace = (
    // The diagrams are 640 wide: a page narrower than its own column reads the typeset ones.
    <SectionsProvider
      value={
        viewport < MAIN_WIDTH || (pageWidth > 0 && pageWidth < MAIN_WIDTH)
          ? sections
          : workbenchSections
      }
    >
      <div
        ref={setScroller}
        id="page"
        data-scroll-restoration-id="page"
        tabIndex={-1}
        onPointerDown={onPointerDown}
        className="relative h-full min-w-0 flex-1 overflow-y-auto outline-none"
        style={pageStyle(bar)}
      >
        <CompileErrorsBanner errors={graph.compileErrors} />
        {showsCheckError && checkError !== null && (
          <div role="alert" className="border-b border-resting bg-panel px-4 py-2">
            <p className="t-strong">Could not run the check.</p>
            <ErrorMessage error={checkError} />
          </div>
        )}
        <Outlet />
      </div>
    </SectionsProvider>
  );

  return (
    <WorkspaceScope
      ws={ws}
      graph={graph}
      links="workbench"
      onJump={(query) => setJump({ open: true, query })}
    >
      {/* The diagrams are 640 wide: a column narrower than the main one reads the typeset ones. */}
      <SectionsProvider value={viewport < MAIN_WIDTH ? sections : workbenchSections}>
        <MarksProvider value={marks}>
          <ShellLayoutProvider value={layout}>
            <header className="sticky top-0 z-20">
              <TopBar
                ws={ws}
                workspaces={workspaces}
                git={git}
                check={check}
                problemsOnly
                compact={compact}
                marks={compact ? undefined : marksSwitch}
                // Places and revisions name things in this workspace only.
                onWorkspace={(next) =>
                  void navigate({
                    to: '/w/$ws',
                    params: { ws: next },
                    search: (prev) => {
                      const { theme, marks: keptMarks } = shellSearch.parse(prev);
                      return { theme, marks: keptMarks };
                    },
                  })
                }
                onJump={openJump}
                onStatus={() => void navigate({ to: '/w/$ws/check', params: { ws }, search: keep })}
                onRevision={() =>
                  void navigate({ to: '/w/$ws/change', params: { ws }, search: keep })
                }
                onMenu={single ? () => setDrawer(true) : undefined}
              />
              <Perspectives
                subject={subject}
                context={subject.kind === 'entity' && search.view === 'context'}
                entity={current}
                findings={check?.diagnostics.length}
              />
            </header>
            {/* A sash's press starts no native drag of a link under it, which would cancel its own. */}
            <div
              style={{ height: PAGE_HEIGHT }}
              className="splits flex"
              onPointerDownCapture={(event) => {
                if (event.target instanceof Element && event.target.classList.contains('sash')) {
                  event.preventDefault();
                }
              }}
            >
              {single ? (
                workspace
              ) : (
                <Panes
                  sidemap={
                    <Sidemap
                      groups={runs}
                      here={
                        inView.size > 0 ? inView : new Set(current === undefined ? [] : [current])
                      }
                      marks={marks}
                      width={SIDEMAP}
                      onSelect={onMap}
                    />
                  }
                  explorer={explorer()}
                  spec={
                    specOpen && (
                      <SpecPane
                        ws={ws}
                        graph={graph}
                        current={current}
                        mapView={mapView}
                        inspect={
                          mapView || documentView
                            ? (detail, actions) => (
                                <EntityInspector
                                  ws={ws}
                                  detail={detail}
                                  onSelect={show}
                                  actions={actions}
                                />
                              )
                            : undefined
                        }
                        pin={documentView ? pinOf(search, setInPlace) : undefined}
                        onClose={() => setInPlace((prev) => ({ ...prev, spec: false }))}
                      />
                    )
                  }
                >
                  {workspace}
                </Panes>
              )}
            </div>
            <Sheet kind="left" label="Explorer" open={drawer} onClose={() => setDrawer(false)}>
              <div className="h-full">{explorer(() => setDrawer(false))}</div>
            </Sheet>
          </ShellLayoutProvider>
        </MarksProvider>
      </SectionsProvider>
      <ShellJump ws={ws} jump={jump} onJump={setJump} onEntity={show} />
    </WorkspaceScope>
  );
}

/** Jump, and where each kind of result takes the reader. */
function ShellJump({
  ws,
  jump,
  onJump,
  onEntity,
}: {
  ws: string;
  jump: JumpState;
  onJump: (jump: JumpState) => void;
  /** An entity picked to be shown where the reader is, not on its page. */
  onEntity: (key: string) => void;
}) {
  const navigate = useNavigate();
  const query = jump.open ? jump.query : undefined;
  return (
    <Jump
      open={jump.open}
      initialQuery={query}
      onOpenChange={(open) => onJump(open ? { open, query } : { open })}
      onPick={(item, page) =>
        match(item)
          .with({ type: 'entity' }, ({ key }) => {
            if (page) {
              void navigate({ to: '/w/$ws/e/$key', params: { ws, key }, search: keep });
            } else {
              onEntity(key);
            }
          })
          .with({ type: 'file' }, ({ path }) => {
            void navigate({ to: '/w/$ws/file/$', params: { ws, _splat: path }, search: keep });
          })
          .with({ type: 'rule' }, ({ rule }) => {
            void navigate({
              to: '/w/$ws/check',
              params: { ws },
              search: (prev) => ({ ...keep(prev), rule }),
            });
          })
          .exhaustive()
      }
    />
  );
}
