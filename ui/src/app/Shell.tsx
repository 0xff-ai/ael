// The shell: one frame for every subject. The top bar, and under it the perspectives (the
// subjects by name). From 1024, the sidemap's column and the Explorer, always there and level
// with the workspace, the Explorer's edge a sash that drags its width. Right of them the
// workspace: one view, whole and scrolling on its own (the System Map full-bleed, the document
// with its margin, a page). Below 1024 the Explorer is a drawer. `frame.ts` decides what shows.
// Chrome components take data and callbacks; this file owns fetching and navigation.
//
// The Explorer, the sidemap and Jump take the reader to an entity where they are looking: on the
// System Map they select it, anywhere else the document scrolls to its passage (`at`).

import { useQuery } from '@tanstack/react-query';
import { Outlet, useLocation, useNavigate, useParams } from '@tanstack/react-router';
import { Allotment, LayoutPriority } from 'allotment';
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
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
import {
  atDocument,
  atMap,
  atSpec,
  carried,
  type Mark,
  marksOf,
  type ShellSearch,
  shellSearch,
  withMark,
} from '../ael/search';
import { WorkspaceScope } from '../atoms';
import { CompileErrorsBanner } from '../chrome/CompileErrorsBanner';
import { Explorer, type Place, type Subject } from '../chrome/Explorer';
import { Jump } from '../chrome/Jump';
import { PERSPECTIVES, Perspectives } from '../chrome/Perspectives';
import { Sheet } from '../chrome/Sheet';
import { Sidemap } from '../chrome/Sidemap';
import { SpecPane } from '../chrome/SpecPane';
import { TopBar } from '../chrome/TopBar';
import { SectionsProvider, sections } from '../document';
import { packsFor } from '../packs/model';
import { RecordPane, RecordSheet } from '../packs/ui/RecordPane';
import { itemId } from '../reading/DocItem';
import { entitiesOf, orderDocument, type Section } from '../reading/order';
import { atPerspective, findPerspective, useWorkbenchPerspectives } from '../Workbench';
import { ShellLayoutProvider } from './document';
import { EXPLORER, MAIN_WIDTH, oneColumn, SIDEMAP, SPEC_PANE, shellLayout } from './frame';
import { useEntitiesInView } from './inView';
import { useShellKeys } from './keyboard';
import { MarksProvider, useMarkData } from './marks';
import { workbenchSections } from './sections';

const subscribeResize = (onChange: () => void) => {
  window.addEventListener('resize', onChange);
  return () => window.removeEventListener('resize', onChange);
};
const useViewportWidth = () => useSyncExternalStore(subscribeResize, () => window.innerWidth);

/** An element, where it sits on screen, and how wide its scroller was then. */
interface Anchor {
  at: Element;
  top: number;
  width: number;
}
const anchorOf = (at: Element, scroller: HTMLElement): Anchor => ({
  at,
  top: at.getBoundingClientRect().top,
  width: scroller.clientWidth,
});
/** Scrolls `scroller` so the anchor is where it was on screen, and keeps it there. */
function putBack(scroller: HTMLElement, anchor: { current: Anchor | undefined }) {
  const kept = anchor.current;
  if (kept === undefined || !kept.at.isConnected || !scroller.contains(kept.at)) return;
  scroller.scrollTop += kept.at.getBoundingClientRect().top - kept.top;
  anchor.current = anchorOf(kept.at, scroller);
}

/** The Explorer's width as the reader last dragged it. */
const EXPLORER_KEY = 'ael.shell.explorer.width';
const readExplorer = (): number => {
  try {
    const kept = Number(localStorage.getItem(EXPLORER_KEY));
    return kept >= EXPLORER.min && kept <= EXPLORER.max ? kept : EXPLORER.preferred;
  } catch {
    return EXPLORER.preferred;
  }
};

/** The docked `.ael` spec pane's width as the reader last dragged it. */
const SPEC_KEY = 'ael.shell.spec.width';
const readSpecWidth = (): number => {
  try {
    const kept = Number(localStorage.getItem(SPEC_KEY));
    return kept >= SPEC_PANE.min && kept <= SPEC_PANE.max ? kept : SPEC_PANE.preferred;
  } catch {
    return SPEC_PANE.preferred;
  }
};

/** Sections flattened to their entity runs: the sidemap's rows and gaps. */
function runsOf(sections: readonly Section[]): ShowEntityDetail[][] {
  return sections.flatMap((s) => {
    const own = [...(s.lead === undefined ? [] : [s.lead]), ...s.items];
    return [...(own.length > 0 ? [own] : []), ...runsOf(s.sections)];
  });
}

function useSubject(ws: string, search: ShellSearch, extraIds: ReadonlySet<string>): Subject {
  const params = useParams({ strict: false }) as { key?: string; _splat?: string; pack?: string };
  const pathname = useLocation({ select: (l) => l.pathname });
  const base = `/w/${encodeURIComponent(ws)}`;
  const rest = pathname.startsWith(base) ? pathname.slice(base.length) : pathname;
  if (params.key !== undefined && rest.startsWith('/e/'))
    return { kind: 'entity', key: params.key };
  if (rest.startsWith('/file/')) return { kind: 'file', path: params._splat ?? '' };
  if (params.pack !== undefined && rest.startsWith('/pack/')) {
    return { kind: 'pack', pack: params.pack };
  }
  if (rest === '/change') return { kind: 'change' };
  if (rest === '/check') return { kind: 'check' };
  return {
    kind: 'system',
    view:
      search.view === 'read' ||
      search.view === 'graph' ||
      search.view === 'spec' ||
      (search.view !== undefined && extraIds.has(search.view))
        ? search.view
        : 'overview',
  };
}

export function Shell({ ws, search }: { ws: string; search: ShellSearch }) {
  const graph = useGraph(ws);
  const navigate = useNavigate();
  const extraPerspectives = useWorkbenchPerspectives();
  const extraIds = useMemo(() => new Set(extraPerspectives.map((p) => p.id)), [extraPerspectives]);
  const subject = useSubject(ws, search, extraIds);
  const activePerspective =
    subject.kind === 'system' ? findPerspective(extraPerspectives, subject.view) : undefined;
  const order = search.order ?? 'layer';
  const ordered = useMemo(() => orderDocument(graph, order), [graph, order]);
  const sequence = useMemo(() => entitiesOf(ordered).map((d) => keyOf(d.entity.key)), [ordered]);
  const runs = useMemo(() => runsOf(ordered), [ordered]);
  const [jump, setJump] = useState<{ open: false } | { open: true; query?: string }>({
    open: false,
  });
  const openJump = useCallback(() => setJump({ open: true }), []);
  const [explorerWidth] = useState(readExplorer);
  const [specWidth] = useState(readSpecWidth);
  const [drawer, setDrawer] = useState(false);
  const toggleSpec = useCallback(
    () =>
      void navigate({
        to: '.',
        search: (prev) => {
          const parsed = shellSearch.parse(prev);
          return { ...parsed, spec: parsed.spec === false ? undefined : false };
        },
        hash: true,
        hashScrollIntoView: false,
        resetScroll: false,
      }),
    [navigate],
  );
  const closeSpec = useCallback(
    () =>
      void navigate({
        to: '.',
        search: (prev) => ({ ...shellSearch.parse(prev), spec: false }),
        hash: true,
        hashScrollIntoView: false,
        resetScroll: false,
      }),
    [navigate],
  );
  const closeRecord = useCallback(
    () =>
      void navigate({
        to: '.',
        search: (prev) => ({ ...shellSearch.parse(prev), rec: undefined }),
        hash: true,
        hashScrollIntoView: false,
        resetScroll: false,
      }),
    [navigate],
  );
  // The workspace's column, which scrolls it. In state: what watches it follows it as it remounts.
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const inView = useEntitiesInView(scroller);
  const viewport = useViewportWidth();
  const layout = shellLayout({ viewport });
  const single = oneColumn(layout);
  const marks = useMarkData(ws, graph, search);
  const pageKey = subject.kind === 'entity' ? subject.key : undefined;
  const mapView =
    subject.kind === 'system' && (subject.view === 'graph' || activePerspective?.usesMap === true);
  const documentView = subject.kind === 'system' && subject.view === 'read';
  const specView = subject.kind === 'system' && subject.view === 'spec';
  const packed = useMemo(() => {
    const packs = packsFor(graph);
    const out = new Map<string, number>();
    for (const d of graph.all) {
      const key = keyOf(d.entity.key);
      const first = packs.rowsFor(key)[0];
      const p = first === undefined ? undefined : packs.get(first.pack);
      if (p !== undefined) out.set(key, p.ordinal);
    }
    return out;
  }, [graph]);
  const record = search.rec === undefined ? undefined : packsFor(graph).row(search.rec);
  const specOpen =
    !single &&
    subject.kind !== 'file' &&
    // A ledger is wide: the `.ael` pane comes up there only to inspect a record.
    (record !== undefined || (!specView && subject.kind !== 'pack' && search.spec !== false));
  /** Where the Explorer, the sidemap and Jump take the reader. */
  const place: Place = mapView ? 'map' : specView ? 'spec' : 'document';
  // The entity the reader is at: the page's, else the one the document, map, or `.ael` view is at.
  const current =
    pageKey ??
    (mapView || documentView || specView || activePerspective !== undefined
      ? search.at
      : undefined);
  const [pageWidth, setPageWidth] = useState(0);
  const toggleExplorer = useCallback(() => setDrawer((d) => !d), []);

  /** Takes the reader to `key` where they are looking (see `place`). */
  const show = useCallback(
    (key: string) =>
      void navigate({
        to: '/w/$ws',
        params: { ws },
        search: (prev) => {
          const parsed = shellSearch.parse(prev);
          if (activePerspective !== undefined) {
            return atPerspective(parsed, activePerspective, key, mapView);
          }
          if (place === 'map') return atMap(parsed, key);
          if (place === 'spec') return atSpec(parsed, key);
          return atDocument(parsed, key);
        },
        resetScroll: false,
      }),
    [navigate, ws, place, activePerspective, mapView],
  );
  useShellKeys({
    ws,
    sequence,
    current,
    along:
      pageKey !== undefined ? 'page' : mapView || documentView || specView ? 'place' : undefined,
    onPlace: show,
    openJump,
    toggleExplorer: single ? toggleExplorer : undefined,
    toggleSpec,
  });

  // Space and the page keys scroll the workspace, the window having nothing to scroll: wherever
  // the reader lands it takes the focus, unless something else holds it.
  const href = useLocation({ select: (l) => l.pathname });
  useEffect(() => {
    void href;
    const held = document.activeElement;
    if (held !== null && held !== document.body) return;
    scroller?.focus({ preventScroll: true });
  }, [scroller, href]);
  // The reader's place in the workspace: what they last pressed, else what sits at its top. When
  // the Explorer's sash narrows the workspace (or widens it back) the text rewraps; the place
  // stays where it was on screen.
  const anchor = useRef<Anchor>(undefined);
  useEffect(() => {
    if (scroller === null) return;
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        // A scroll the rewrap made (the browser keeping its own anchor) is not the reader's.
        const width = anchor.current?.width;
        if (width !== undefined && width !== scroller.clientWidth) return;
        const box = scroller.getBoundingClientRect();
        const at = document.elementFromPoint(box.left + 48, box.top + 24);
        if (at !== null && scroller.contains(at)) anchor.current = anchorOf(at, scroller);
      });
    };
    scroller.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      scroller.removeEventListener('scroll', onScroll);
    };
  }, [scroller]);
  useLayoutEffect(() => {
    if (scroller === null) return;
    let width = scroller.clientWidth;
    setPageWidth(width);
    const observer = new ResizeObserver(() => {
      if (scroller.clientWidth === width) return;
      width = scroller.clientWidth;
      putBack(scroller, anchor);
      setPageWidth(width);
    });
    observer.observe(scroller);
    return () => observer.disconnect();
  }, [scroller]);
  useLayoutEffect(() => {
    void pageWidth;
    if (scroller !== null) putBack(scroller, anchor);
  }, [pageWidth, scroller]);

  // The served workspaces, plus the pinned GitHub workspace this route compiles in the browser.
  const listed = useQuery(workspacesQuery()).data?.workspaces;
  const workspaces = useMemo(() => workspaceChoices(listed ?? [], ws), [listed, ws]);
  const git = useQuery(gitQuery(ws)).data;
  const overview = subject.kind === 'system' && subject.view === 'overview';
  const map = useQuery({ ...mapQuery(ws), enabled: overview });
  const ready = !overview || !map.isPending;
  const [paintedWorkspace, setPaintedWorkspace] = useState<string>();
  useEffect(() => {
    if (!ready) return;
    // Let the browser paint the overview before starting source analysis.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => setPaintedWorkspace(ws));
    });
    return () => cancelAnimationFrame(frame);
  }, [ready, ws]);
  const check = useQuery({ ...checkQuery(ws), enabled: ready && paintedWorkspace === ws }).data;
  const findings = check?.diagnostics.length;

  const keep = (prev: unknown) => carried(shellSearch.parse(prev));
  const here = inView.size > 0 ? inView : new Set(current === undefined ? [] : [current]);
  const marksSwitch = {
    on: marksOf(search),
    onToggle: (mark: Mark, on: boolean) =>
      void navigate({
        to: '.',
        search: (prev) => withMark(shellSearch.parse(prev), mark, on),
        // Marks annotate what is on screen: the place (a file's `#L` lines) stays.
        hash: true,
        hashScrollIntoView: false,
        resetScroll: false,
      }),
  };
  const compact = layout.topBar === 'compact';
  /** A sidemap row: in the document its passage scrolls into view; elsewhere, the document there. */
  const onMap = (key: string, { scrub }: { scrub: boolean }) => {
    const passage = documentView ? document.getElementById(itemId(key)) : null;
    if (passage !== null) {
      const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
      passage.scrollIntoView({ block: 'start', behavior: scrub || still ? 'instant' : 'smooth' });
      return;
    }
    if (!scrub) show(key);
  };
  const explorer = (inDrawer: boolean) => (
    <Explorer
      graph={graph}
      order={order}
      current={current}
      currentFile={subject.kind === 'file' ? subject.path : undefined}
      place={place}
      marks={marks}
      onOrder={(next) =>
        void navigate({
          to: '.',
          search: (prev) => ({
            ...shellSearch.parse(prev),
            order: next === 'layer' ? undefined : next,
          }),
          hash: true,
          hashScrollIntoView: false,
          resetScroll: false,
        })
      }
      onFollow={inDrawer ? () => setDrawer(false) : undefined}
      onClose={inDrawer ? () => setDrawer(false) : undefined}
      marksSwitch={compact ? marksSwitch : undefined}
    />
  );
  // The diagrams are 640 wide: a page narrower than its own column reads the typeset ones.
  const pageSections =
    viewport < MAIN_WIDTH || (pageWidth > 0 && pageWidth < MAIN_WIDTH)
      ? sections
      : workbenchSections;
  const workspace = (
    <SectionsProvider value={pageSections}>
      <div
        ref={setScroller}
        id="page"
        data-scroll-restoration-id="page"
        tabIndex={-1}
        onPointerDown={(e) => {
          if (scroller !== null && e.target instanceof Element) {
            anchor.current = anchorOf(e.target, scroller);
          }
        }}
        className="relative h-full min-w-0 flex-1 overflow-y-auto outline-none [--page-top:0px]"
      >
        <CompileErrorsBanner errors={graph.compileErrors} />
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
                      const { theme, marks } = shellSearch.parse(prev);
                      return { theme, marks };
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
                findings={findings}
              />
            </header>
            {/* A sash's press starts no native drag of a link under it, which would cancel its own. */}
            <div
              style={{ height: `calc(100dvh - ${40 + PERSPECTIVES}px)` }}
              className="splits flex"
              onPointerDownCapture={(e) => {
                if (e.target instanceof Element && e.target.classList.contains('sash')) {
                  e.preventDefault();
                }
              }}
            >
              {single ? (
                workspace
              ) : (
                <Allotment
                  proportionalLayout={false}
                  onDragEnd={(sizes) => {
                    const width = (sizes[0] ?? 0) - SIDEMAP;
                    if (width >= EXPLORER.min) {
                      try {
                        localStorage.setItem(EXPLORER_KEY, String(Math.round(width)));
                      } catch {}
                    }
                    const specSize = sizes[2];
                    if (specOpen && specSize !== undefined && specSize >= SPEC_PANE.min) {
                      try {
                        localStorage.setItem(SPEC_KEY, String(Math.round(specSize)));
                      } catch {}
                    }
                  }}
                >
                  <Allotment.Pane
                    minSize={SIDEMAP + EXPLORER.min}
                    maxSize={SIDEMAP + EXPLORER.max}
                    preferredSize={SIDEMAP + explorerWidth}
                  >
                    <div className="flex h-full bg-panel">
                      <div className="flex h-full shrink-0 flex-col" style={{ width: SIDEMAP }}>
                        <Sidemap
                          groups={runs}
                          here={here}
                          marks={marks}
                          packed={packed}
                          width={SIDEMAP}
                          onSelect={onMap}
                        />
                      </div>
                      <nav
                        aria-label="Explorer"
                        className="h-full min-w-0 flex-1 overflow-hidden border-resting border-l"
                      >
                        {explorer(false)}
                      </nav>
                    </div>
                  </Allotment.Pane>
                  <Allotment.Pane priority={LayoutPriority.High} minSize={320}>
                    <div className="flex h-full">{workspace}</div>
                  </Allotment.Pane>
                  {/* Always there, shown or hidden: a pane mounting mid-session would make the
                      split re-spread every size, widening the Explorer. */}
                  <Allotment.Pane
                    minSize={SPEC_PANE.min}
                    maxSize={SPEC_PANE.max}
                    preferredSize={specWidth}
                    visible={specOpen}
                  >
                    {specOpen && (
                      <div className="flex h-full border-resting border-l">
                        {record !== undefined ? (
                          <RecordPane row={record} onClose={closeRecord} />
                        ) : (
                          <SpecPane
                            ws={ws}
                            graph={graph}
                            current={current}
                            mapView={mapView}
                            documentView={documentView}
                            onClose={closeSpec}
                          />
                        )}
                      </div>
                    )}
                  </Allotment.Pane>
                </Allotment>
              )}
            </div>
            {single && <RecordSheet row={record} onClose={closeRecord} />}
            <Sheet kind="left" label="Explorer" open={drawer} onClose={() => setDrawer(false)}>
              <div className="h-full">{explorer(true)}</div>
            </Sheet>
          </ShellLayoutProvider>
        </MarksProvider>
      </SectionsProvider>
      <Jump
        graph={graph}
        open={jump.open}
        initialQuery={jump.open ? jump.query : undefined}
        onOpenChange={(open) =>
          setJump(
            open ? { open: true, query: jump.open ? jump.query : undefined } : { open: false },
          )
        }
        onPick={(item, page) => {
          if (item.type === 'entity') {
            if (page) {
              void navigate({
                to: '/w/$ws/e/$key',
                params: { ws, key: item.key },
                search: keep,
              });
            } else {
              show(item.key);
            }
          } else if (item.type === 'file') {
            void navigate({
              to: '/w/$ws/file/$',
              params: { ws, _splat: item.path },
              search: keep,
            });
          } else {
            void navigate({
              to: '/w/$ws/check',
              params: { ws },
              search: (prev) => ({ ...keep(prev), rule: item.rule }),
            });
          }
        }}
      />
    </WorkspaceScope>
  );
}
