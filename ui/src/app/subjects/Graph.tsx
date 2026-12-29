// `/w/$ws?view=graph`: the System Map, the atlas, full bleed. The system's components and
// interfaces (C4-style: containers closed into cards until opened, or, scoped, one component's
// interior) laid out by ELK, its controls floating over it: the level, the overlays, the
// interfaces, show all, the Agent Spotlight and the cross-cutting entities. Hover or selection
// brings up the node's card, which reads it in the document, opens its page, or opens it up.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { XIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { Link, useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ComponentProps, ReactNode, RefObject } from 'react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { carriedQuery, useGraph, useMapReport } from '../../ael/api';
import type { Graph } from '../../ael/graph';
import { keyOf } from '../../ael/keys';
import type { ContextScope } from '../../ael/schema';
import type { Overlay, ShellSearch } from '../../ael/search';
import {
  atMap,
  carried,
  OVERLAY_LABEL,
  OVERLAYS,
  overlaysOf,
  shellSearch,
  withOverlay,
} from '../../ael/search';
import { Canvas, EdgeLine, REL_LABEL } from '../../atlas/Canvas';
import type { SpotClass, Spotlight, TrustMark } from '../../atlas/focus';
import {
  hasTrust,
  highlightOf,
  markWords,
  NO_HIGHLIGHT,
  rollMarks,
  spotClass,
  spotlightOf,
  trustCrossings,
  trustOf,
  visibleEdges,
} from '../../atlas/focus';
import { nodeTitle, useAtlasDrawing } from '../../atlas/geometry';
import { Glyphs, TRUST_ICON } from '../../atlas/NodeCard';
import type { AtlasEdge, AtlasRel, Projection } from '../../atlas/projection';
import { containersOf, levelOf, openParam, project, systemView } from '../../atlas/projection';
import { ErrorMessage, HazardSwatch, KindIcon, Ref } from '../../atoms';
import { SEGMENT, SEGMENTS, SWITCH, SWITCH_NAME } from '../../chrome/controls';
import { EntitySummaryCard } from '../../chrome/EntitySummaryCard';
import { kindPlural } from '../../reading/order';
import { ContextView, hasMapContext } from '../../review';
import { useShellLayout } from '../document';
import { oneColumn } from '../frame';
import { useMarks } from '../marks';
import { DelayedReading } from '../states';
import { ScopeSelect } from './Context';

/** The floating column on the right: the node's card and the cross-cutting entities. */
const SIDE_W = 320;
const GUTTER = 12;
/** Room the zoom controls take at the top band's right end. */
const ZOOM_W = 200;
/** A hover's card waits this long, so sweeping across the map does not flicker it. */
const CARD_DELAY = 140;

/** The trust overlay: glyphs per drawn node, and the edges that cross privilege levels. */
function trustOverlay(graph: Graph, shown: Projection, edges: readonly AtlasEdge[]) {
  const glyphs = new Map<string, TrustMark[]>();
  for (const key of shown.standsFor.values()) {
    const trustMarks = trustOf(graph, key);
    if (trustMarks.length > 0) {
      glyphs.set(key, trustMarks);
    }
  }
  return { glyphs, crossings: trustCrossings(graph, edges) };
}

/** Whether the reader is picking a spotlight root. Esc gives up. */
function usePicking() {
  const [picking, setPicking] = useState(false);
  useEffect(() => {
    if (!picking) {
      return;
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setPicking(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [picking]);
  return [picking, setPicking] as const;
}

/** The spotlight on the map: its root and scope from the search params, and picking its root. */
function useMapSpotlight(
  {
    ws,
    graph,
    projection,
    at,
    search,
  }: {
    ws: string;
    graph: Graph;
    projection: Projection;
    /** The selected entity. */
    at: string | undefined;
    search: ShellSearch;
  },
  onSearch: SetSearch,
) {
  const [picking, setPicking] = usePicking();
  const spot = search.spot !== undefined && graph.get(search.spot) ? search.spot : undefined;
  const scope = search.contextScope ?? 'essential';
  const { spotlight, error } = useSpotlight(ws, projection, spot, scope);
  const pickEntity = (entityKey: string) => {
    setPicking(false);
    onSearch((prev) => ({ ...atMap(prev, entityKey), spot: entityKey }), false);
  };
  /** On, the spotlight takes the selected entity, or waits for one to be picked. */
  const onSwitch = (on: boolean) => {
    if (on && at === undefined) {
      setPicking(true);
      return;
    }
    if (!on) {
      setPicking(false);
    }
    onSearch((prev) => ({ ...prev, spot: on ? at : undefined }));
  };
  return {
    spot,
    scope,
    spotlight,
    error,
    picking,
    onPick: picking ? pickEntity : undefined,
    onSwitch,
  };
}

/** The map the search params ask for: its level, what is open in it, and its drawing. */
function useMapDrawing(graph: Graph, search: ShellSearch) {
  const level = useMemo(() => levelOf(graph, search.scope), [graph, search.scope]);
  const component = level.kind === 'scope' ? level.component : undefined;
  const view = useMemo(
    () => systemView(graph, search.open, search.ports),
    [graph, search.open, search.ports],
  );
  const projection = useMemo(() => project(graph, level, view), [graph, level, view]);
  const drawing = useAtlasDrawing(projection, graph);
  // What is on screen: the last drawing's projection until the next one is laid out.
  const shown = drawing?.projection ?? projection;
  return { component, view, drawing, shown };
}

/** The overlays that are on, the edges they leave, and what the trust overlay marks. */
function useOverlays(graph: Graph, shown: Projection, search: ShellSearch) {
  const overlays = overlaysOf(search);
  const trustable = useMemo(() => hasTrust(graph), [graph]);
  const edges = useMemo(() => visibleEdges(shown.edges, overlays), [shown, overlays]);
  const trust = useMemo(
    () => (trustable && overlays.has('trust') ? trustOverlay(graph, shown, edges) : undefined),
    [trustable, overlays, shown, graph, edges],
  );
  return { overlays, trustable, edges, trust };
}

export function GraphView({ ws, search }: { ws: string; search: ShellSearch }) {
  const graph = useGraph(ws);
  const map = useMapReport(ws);
  const navigate = useNavigate();
  const stacked = oneColumn(useShellLayout());
  const { component, view, drawing, shown } = useMapDrawing(graph, search);

  const set: SetSearch = (patch, replace = true) =>
    void navigate({
      to: '.',
      search: (prev) => patch(shellSearch.parse(prev)),
      replace,
      resetScroll: false,
    });

  const { overlays, trustable, edges, trust } = useOverlays(graph, shown, search);

  const [hover, setHover] = useState<string>();
  const at = search.at !== undefined && graph.get(search.at) !== undefined ? search.at : undefined;
  const focus = hover ?? at;
  const highlight = useMemo(
    () => (focus === undefined ? NO_HIGHLIGHT : highlightOf(graph, shown, focus)),
    [graph, shown, focus],
  );
  const markData = useMarks();
  const marks = useMemo(() => rollMarks(shown, markData), [shown, markData]);
  const hovered = useSettled(hover, CARD_DELAY);

  const { spot, spotlight, picking, onPick, ...spotlightState } = useMapSpotlight(
    { ws, graph, projection: shown, at, search },
    set,
  );

  const [railOpen, setRailOpen] = useState(false);
  const [contextOpen, setContextOpen] = useState(false);
  const hasContext = hasMapContext(map?.context);

  const toggle = (container: string, open: boolean) => {
    const next = new Set(view.open);
    if (open) {
      next.add(container);
    } else {
      next.delete(container);
    }
    setHover(undefined);
    set((prev) => ({ ...prev, open: openParam(graph, next) }), false);
  };
  const drill = (entityKey: string) => {
    setHover(undefined);
    set((prev) => ({ ...prev, scope: entityKey }), false);
  };

  const toolbarRef = useRef<HTMLDivElement>(null);
  const toolbarH = useHeight(toolbarRef);
  const sheetRef = useRef<HTMLDivElement>(null);
  const sheetH = useHeight(sheetRef);
  // When the docked `.ael` pane is open on desktop (default), it hosts the unified `.ael | Summary`
  // panel so the System map never shows two competing right-hand sidebars.
  const dockedSpec = !stacked && search.spec !== false;
  // The card stays for the selection; a hover only previews over it.
  const cardKey = dockedSpec ? undefined : (hovered ?? at);
  const side = !stacked && ((!dockedSpec && at !== undefined) || railOpen);
  const sideW = side ? SIDE_W + GUTTER * 2 : 0;
  const inset = {
    top: toolbarH + GUTTER + 8,
    right: sideW,
    bottom: stacked ? sheetH : 0,
    left: 0,
  };

  if (graph.all.length === 0 && hasContext) {
    return <ContextPage context={map?.context} />;
  }

  return (
    <main
      aria-label="System map"
      data-testid="graph"
      className="relative h-full min-h-[420px] overflow-hidden"
    >
      <div className="absolute inset-0">
        {drawing === null ? (
          <DelayedReading />
        ) : (
          <Canvas
            graph={graph}
            drawing={drawing}
            edges={edges}
            // Under the spotlight its classes fade the drawing; the focus only inks its edges.
            highlight={spotlight === undefined ? highlight : { ...highlight, keys: new Set() }}
            steps={overlays.has('flows')}
            spotlight={spotlight}
            marks={marks}
            trust={trust}
            selected={at === undefined ? undefined : shown.standsFor.get(at)}
            onPick={onPick}
            onHover={setHover}
            onSelect={(entityKey) => {
              if (entityKey === undefined && search.at !== undefined) {
                set((prev) => ({ ...prev, at: undefined }));
              }
            }}
            onDrill={drill}
            onToggle={toggle}
            label={
              component === undefined
                ? 'System graph'
                : `${nodeTitle(graph, component).text} interior`
            }
            inset={inset}
            controls={stacked ? 'bottom' : 'top'}
          />
        )}
      </div>
      <div
        className="pointer-events-none absolute flex flex-col gap-2"
        style={{
          top: GUTTER,
          left: GUTTER,
          right: (side ? sideW : GUTTER) + (stacked ? 0 : ZOOM_W),
        }}
      >
        <div className="max-w-full min-w-0 self-start">
          <MapToolbar
            toolbarRef={toolbarRef}
            stacked={stacked}
            picking={picking && spot === undefined}
            levels={
              <Levels
                ws={ws}
                graph={graph}
                component={component}
                systemTitle={map?.context?.system?.title ?? undefined}
              />
            }
            spotlight={
              spot !== undefined && (
                <SpotlightBar
                  root={spot}
                  scope={spotlightState.scope}
                  error={spotlightState.error}
                  onScope={(next) => set((prev) => ({ ...prev, contextScope: next }))}
                  onClose={() => set((prev) => ({ ...prev, spot: undefined }))}
                />
              )
            }
          >
            <OverlaySwitch
              overlays={overlays}
              trustable={trustable}
              stacked={stacked}
              onSearch={set}
            />
            <MapSwitches
              graph={graph}
              scoped={component !== undefined}
              ports={view.ports}
              allOpen={search.open === 'all'}
              stacked={stacked}
              onSearch={set}
            >
              <Toggle
                pressed={spot !== undefined || picking}
                onPressedChange={spotlightState.onSwitch}
                className={SWITCH}
              >
                Spotlight
              </Toggle>
              {hasContext && (
                <Toggle pressed={contextOpen} onPressedChange={setContextOpen} className={SWITCH}>
                  Context
                </Toggle>
              )}
              {shown.rail.length > 0 && (
                <Toggle pressed={railOpen} onPressedChange={setRailOpen} className={SWITCH}>
                  Cross-cutting
                </Toggle>
              )}
            </MapSwitches>
          </MapToolbar>
        </div>
        {contextOpen && hasContext && (
          <ContextPanel context={map?.context} onClose={() => setContextOpen(false)} />
        )}
      </div>
      {!stacked && (
        <MapKey
          edges={edges}
          projection={shown}
          spotlight={spotlight !== undefined}
          trust={trust}
          marks={marks}
          right={side ? sideW : GUTTER}
        />
      )}
      <MapSide
        stacked={stacked}
        sheetRef={sheetRef}
        card={
          cardKey !== undefined && (
            <EntitySummaryCard
              ws={ws}
              graph={graph}
              projection={shown}
              entity={cardKey}
              mapCard
              pinned={cardKey === at}
              onToggle={toggle}
              onDrill={drill}
              onClose={() => set((prev) => ({ ...prev, at: undefined }))}
              onKeep={() => setHover(cardKey)}
            />
          )
        }
        rail={
          railOpen &&
          shown.rail.length > 0 && (
            <CrossCutting
              graph={graph}
              projection={shown}
              highlight={spotlight === undefined ? highlight.keys : new Set()}
              spotlight={spotlight}
              marks={marks}
              selected={at}
              onPick={onPick}
              onHover={setHover}
            />
          )
        }
      />
    </main>
  );
}

/** The map of a workspace that declares its context but no entities: the context alone. */
function ContextPage({ context }: { context: ComponentProps<typeof ContextView>['context'] }) {
  return (
    <main
      aria-label="System map"
      data-testid="graph"
      className="h-full min-h-[420px] overflow-y-auto px-5 py-6"
    >
      <div className="mx-auto flex max-w-[640px] flex-col gap-6">
        <ContextView context={context} />
      </div>
    </main>
  );
}

/** The key to what the map draws now, in its bottom right corner. */
function MapKey({
  edges,
  projection,
  spotlight,
  trust,
  marks,
  right,
}: {
  edges: readonly AtlasEdge[];
  projection: Projection;
  spotlight: boolean;
  trust: ReturnType<typeof trustOverlay> | undefined;
  marks: ReturnType<typeof rollMarks>;
  /** Its distance from the map's right edge, clear of the side column. */
  right: number;
}) {
  return (
    <div
      className="pointer-events-none absolute flex max-w-[50%] justify-end"
      style={{ right, bottom: GUTTER }}
    >
      <div className="pointer-events-auto border border-resting bg-ground/95 px-2.5 py-1">
        <Key
          rels={[...new Set(edges.map((e) => e.rel))]}
          hasForbids={projection.edges.some((e) => e.rel === 'forbids')}
          spotlight={spotlight}
          trust={trust === undefined ? [] : [...new Set([...trust.glyphs.values()].flat())]}
          crossings={trust !== undefined && trust.crossings.size > 0}
          findings={marks.values().some((m) => m.findings > 0)}
        />
      </div>
    </div>
  );
}

/** Changes the map's search params: in place, or as a new history entry with `replace` false. */
type SetSearch = (patch: (prev: ShellSearch) => ShellSearch, replace?: boolean) => void;

/** The controls over the map: a row of them, and the spotlight's own under it. */
function MapToolbar({
  toolbarRef,
  stacked,
  picking,
  levels,
  spotlight,
  children,
}: {
  toolbarRef: RefObject<HTMLDivElement | null>;
  stacked: boolean;
  /** The next click on a node picks the spotlight's root. */
  picking: boolean;
  levels: ReactNode;
  spotlight: ReactNode;
  children: ReactNode;
}) {
  // A phone has no room for three rows of controls: they scroll sideways as one strip instead.
  const row = stacked
    ? 'flex min-w-0 flex-nowrap items-center gap-x-3 overflow-x-auto'
    : 'flex flex-wrap items-center gap-x-5 gap-y-2';
  return (
    <div
      ref={toolbarRef}
      data-testid="map-toolbar"
      className="pointer-events-auto flex min-w-0 max-w-full flex-col gap-2 border border-resting bg-ground/95 px-3 py-2"
    >
      <div data-testid="map-toolbar-row" className={row}>
        <h1 className="sr-only">System map</h1>
        <div className={stacked ? 'flex min-w-0 shrink-0' : 'contents'}>{levels}</div>
        {children}
      </div>
      {/* The canvas's dashed outline and crosshair show it; a screen reader hears it. */}
      <p className="sr-only" aria-live="polite">
        {picking ? 'Pick an entity for the spotlight' : ''}
      </p>
      {spotlight}
    </div>
  );
}

function OverlaySwitch({
  overlays,
  trustable,
  stacked,
  onSearch,
}: {
  overlays: ReadonlySet<Overlay>;
  /** The graph declares security bindings, so the trust overlay has something to show. */
  trustable: boolean;
  stacked: boolean;
  onSearch: SetSearch;
}) {
  return (
    <span className={stacked ? 'flex shrink-0 flex-nowrap items-center' : 'flex items-center'}>
      <span className={SWITCH_NAME}>Overlays</span>
      <ToggleGroup
        aria-label="Overlays"
        multiple
        value={OVERLAYS.filter((o) => overlays.has(o))}
        onValueChange={(value) => {
          for (const overlay of OVERLAYS) {
            const on = value.includes(overlay);
            if (on !== overlays.has(overlay)) {
              onSearch((prev) => withOverlay(prev, overlay, on));
            }
          }
        }}
        className={clsx(SEGMENTS, stacked ? 'shrink-0 flex-nowrap' : 'flex-wrap')}
      >
        {OVERLAYS.filter((o) => o !== 'trust' || trustable).map((overlay: Overlay) => (
          <Toggle key={overlay} value={overlay} className={SEGMENT}>
            {OVERLAY_LABEL[overlay]}
          </Toggle>
        ))}
      </ToggleGroup>
    </span>
  );
}

/** What the map draws (interfaces, every container open), then the switches given as children. */
function MapSwitches({
  graph,
  scoped,
  ports,
  allOpen,
  stacked,
  onSearch,
  children,
}: {
  graph: Graph;
  /** The map shows one component's interior, which has neither. */
  scoped: boolean;
  ports: boolean;
  allOpen: boolean;
  stacked: boolean;
  onSearch: SetSearch;
  children: ReactNode;
}) {
  return (
    <div
      className={
        stacked
          ? 'flex shrink-0 flex-nowrap items-center gap-2'
          : 'flex flex-wrap items-center gap-2'
      }
    >
      {!scoped && graph.byKind('interface').length > 0 && (
        <Toggle
          pressed={ports}
          onPressedChange={(on) => onSearch((prev) => ({ ...prev, ports: on }))}
          className={SWITCH}
        >
          Interfaces
        </Toggle>
      )}
      {!scoped && containersOf(graph).length > 0 && (
        <Toggle
          pressed={allOpen}
          onPressedChange={(on) =>
            onSearch((prev) => ({ ...prev, open: on ? 'all' : undefined, ports: undefined }), false)
          }
          className={SWITCH}
        >
          Show all
        </Toggle>
      )}
      {children}
    </div>
  );
}

function ContextPanel({
  context,
  onClose,
}: {
  context: ComponentProps<typeof ContextView>['context'];
  onClose: () => void;
}) {
  return (
    <aside
      aria-label="Workspace context"
      data-testid="graph-context-panel"
      className="pointer-events-auto relative max-h-[60vh] w-full max-w-[520px] overflow-y-auto border border-resting bg-ground/98 px-4 py-3"
    >
      <button
        type="button"
        aria-label="Close context"
        title="Close context"
        onClick={onClose}
        className="touch-hit absolute top-2 right-2 flex size-6 items-center justify-center text-secondary hover:text-ink"
      >
        <XIcon size={14} aria-hidden />
      </button>
      <ContextView context={context} />
    </aside>
  );
}

/** The node's card and the cross-cutting entities: a column on the right, or a phone's sheet. */
function MapSide({
  stacked,
  sheetRef,
  card,
  rail,
}: {
  stacked: boolean;
  sheetRef: RefObject<HTMLDivElement | null>;
  card: ReactNode;
  rail: ReactNode;
}) {
  if (card === false && rail === false) {
    return null;
  }
  if (stacked) {
    return (
      <div
        ref={sheetRef}
        className="absolute inset-x-0 bottom-0 flex max-h-[50%] flex-col gap-4 overflow-y-auto border-resting border-t bg-ground px-5 pt-4 pb-[calc(1rem+env(safe-area-inset-bottom,0px))]"
      >
        {card}
        {rail}
      </div>
    );
  }
  return (
    <div
      className="pointer-events-none absolute flex flex-col gap-3"
      style={{ top: GUTTER, right: GUTTER, bottom: GUTTER, width: SIDE_W }}
    >
      {card !== false && (
        <div className="pointer-events-auto max-h-[60%] shrink-0 overflow-y-auto border border-resting bg-ground px-4 py-3">
          {card}
        </div>
      )}
      {rail !== false && (
        <aside
          aria-label="Cross-cutting"
          className="pointer-events-auto min-h-0 flex-1 overflow-y-auto border border-resting bg-ground px-4 py-3"
        >
          {rail}
        </aside>
      )}
    </div>
  );
}

/** `value`, once it has held still for `ms`. */
function useSettled<T>(value: T | undefined, ms: number): T | undefined {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

/** An element's border-box height, kept current. */
function useHeight(ref: RefObject<HTMLElement | null>): number {
  const [h, setH] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (el === null) {
      setH(0);
      return;
    }
    const read = () => setH(el.offsetHeight);
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  });
  return h;
}

// ---------------------------------------------------------------- levels

/** `component` and the components it is nested in, outermost first. */
function chainOf(graph: Graph, component: string): string[] {
  const out = [component];
  for (let at = component; ; ) {
    const parent = graph.outgoing(at, 'parent')[0];
    if (parent === undefined) {
      break;
    }
    at = keyOf(parent.dst);
    if (out.includes(at)) {
      break;
    }
    out.unshift(at);
  }
  return out;
}

/** System, then each component down to the scoped one: links up, the last one current. */
function Levels({
  ws,
  graph,
  component,
  systemTitle,
}: {
  ws: string;
  graph: Graph;
  component?: string;
  systemTitle?: string;
}) {
  const rootLabel = systemTitle ?? 'System';
  const chain = component === undefined ? [] : chainOf(graph, component);
  const link = 't-body underline decoration-accent decoration-[1.5px] underline-offset-[3px]';
  const to = (scope: string | undefined) => (prev: unknown) => ({
    ...carried(shellSearch.parse(prev)),
    ...pick(shellSearch.parse(prev)),
    view: 'graph' as const,
    scope,
  });
  return (
    <nav aria-label="Level" className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
      {chain.length === 0 ? (
        <span className="t-strong" aria-current="page">
          {rootLabel}
        </span>
      ) : (
        <Link to="/w/$ws" params={{ ws }} search={to(undefined)} className={link}>
          {rootLabel}
        </Link>
      )}
      {chain.map((componentKey, i) => {
        const title = nodeTitle(graph, componentKey);
        const cls = title.mono ? 't-mono' : 't-body';
        return (
          <span key={componentKey} className="flex min-w-0 items-baseline gap-x-1.5">
            <span aria-hidden className="t-body text-tertiary">
              /
            </span>
            {i === chain.length - 1 ? (
              <span className={clsx(cls, 'min-w-0 break-words font-medium')} aria-current="page">
                {title.text}
              </span>
            ) : (
              <Link
                to="/w/$ws"
                params={{ ws }}
                search={to(componentKey)}
                className={clsx(link, cls, 'min-w-0 break-words')}
              >
                {title.text}
              </Link>
            )}
          </span>
        );
      })}
    </nav>
  );
}

/** The graph's own controls, which a move between its levels keeps. */
const pick = (search: ShellSearch): Partial<ShellSearch> => ({
  overlays: search.overlays,
  open: search.open,
  ports: search.ports,
  spot: search.spot,
  contextScope: search.contextScope,
  snippets: search.snippets,
});

// ---------------------------------------------------------------- spotlight

function useSpotlight(
  ws: string,
  projection: Projection,
  root: string | undefined,
  scope: ContextScope,
) {
  const enabled = root !== undefined;
  const fullQuery = useQuery({ ...carriedQuery(ws, root ?? '', 'full'), enabled });
  const essentialQuery = useQuery({ ...carriedQuery(ws, root ?? '', 'essential'), enabled });
  const full = fullQuery.data;
  const essential = essentialQuery.data;
  const spotlight = useMemo(
    () =>
      root === undefined || full === undefined || essential === undefined
        ? undefined
        : spotlightOf(projection, root, { full, essential, scope }),
    [projection, root, full, essential, scope],
  );
  return {
    spotlight,
    error: enabled ? (fullQuery.error ?? essentialQuery.error) : null,
  };
}

function SpotlightBar({
  root,
  scope,
  error,
  onScope,
  onClose,
}: {
  root: string;
  scope: ContextScope;
  error?: unknown;
  onScope: (scope: ContextScope) => void;
  onClose: () => void;
}) {
  return (
    <section
      aria-label="Agent spotlight"
      className="flex flex-col gap-2 border-resting border-l-[3px] pl-3 sm:flex-row sm:flex-wrap sm:items-center sm:gap-x-4"
    >
      <div className="flex min-w-0 items-center gap-2">
        <span className={SWITCH_NAME}>Spotlight</span>
        <span className="min-w-0 truncate">
          <Ref entityKey={root} />
        </span>
        <button
          type="button"
          aria-label="Close spotlight"
          title="Close spotlight"
          onClick={onClose}
          className="touch-hit flex size-6 shrink-0 items-center justify-center text-secondary hover:text-ink"
        >
          <XIcon size={14} aria-hidden />
        </button>
      </div>
      <ScopeSelect value={scope} onChange={onScope} />
      {error != null && (
        <div role="alert" className="w-full flex flex-col gap-1">
          <p className="t-note">Could not load spotlight scope.</p>
          <ErrorMessage error={error} />
        </div>
      )}
    </section>
  );
}

// ---------------------------------------------------------------- key

const SPOT_SWATCH: Record<Exclude<SpotClass, 'out'>, string> = {
  root: 'bg-invert',
  kept: 'bg-yellow',
  related: 'border-[1.5px] border-dashed border-rail bg-ground',
};

const SPOT_LABEL: Record<Exclude<SpotClass, 'out'>, string> = {
  root: 'root',
  kept: 'in scope',
  related: 'full only',
};

const SPOT_FILL: Record<SpotClass, string> = {
  root: 'bg-invert text-on-invert',
  kept: 'bg-yellow text-bar',
  related: 'text-secondary',
  out: '',
};

const SPOT_ARIA_WORD: Partial<Record<SpotClass, string>> = {
  root: 'root',
  kept: 'in scope',
  related: 'related',
};

const SPOT_ICON_INK: Partial<Record<SpotClass, string>> = {
  root: 'text-on-invert',
  kept: 'text-bar',
};

/** What the drawing's strokes and fills mean, for what is on screen. */
function Key({
  rels,
  hasForbids,
  spotlight,
  trust,
  crossings,
  findings,
}: {
  rels: readonly AtlasRel[];
  hasForbids: boolean;
  spotlight: boolean;
  trust: readonly TrustMark[];
  crossings: boolean;
  findings: boolean;
}) {
  const items: ReactNode[] = rels.map((rel) => (
    <KeyItem key={rel} label={REL_LABEL[rel]} tone={rel === 'forbids' ? 'forbid' : undefined}>
      <svg aria-hidden width={32} height={12} className="overflow-visible">
        <EdgeLine
          points={[
            { x: 1, y: 6 },
            { x: 31, y: 6 },
          ]}
          rel={rel}
          paint={rel === 'forbids' ? 'forbid' : 'rail'}
        />
      </svg>
    </KeyItem>
  ));
  if (hasForbids && !rels.includes('forbids')) {
    items.push(
      <KeyItem key="forbids-card" label="forbids" tone="forbid">
        <svg aria-hidden width={32} height={12} className="overflow-visible">
          <EdgeLine
            points={[
              { x: 1, y: 6 },
              { x: 31, y: 6 },
            ]}
            rel="forbids"
            paint="forbid"
          />
        </svg>
      </KeyItem>,
    );
  }
  if (spotlight) {
    for (const cls of ['root', 'kept', 'related'] as const) {
      items.push(
        <KeyItem key={cls} label={SPOT_LABEL[cls]}>
          <span aria-hidden className={clsx('inline-block h-3 w-5', SPOT_SWATCH[cls])} />
        </KeyItem>,
      );
    }
    items.push(
      <KeyItem key="essential" label="essential">
        <span aria-hidden className="inline-block h-3 w-5 border-[1.5px] border-ink p-px">
          <span className="block h-full w-full border border-rail" />
        </span>
      </KeyItem>,
    );
  }
  if (findings) {
    items.push(
      <KeyItem key="findings" label="findings">
        <HazardSwatch />
      </KeyItem>,
    );
  }
  for (const trustMark of trust) {
    items.push(
      <KeyItem key={trustMark} label={trustMark}>
        <TrustGlyph mark={trustMark} />
      </KeyItem>,
    );
  }
  if (crossings) {
    items.push(
      <KeyItem key="crossing" label="crosses privilege">
        <svg aria-hidden width={28} height={12}>
          <line x1={1} y1={6} x2={27} y2={6} className="stroke-ink" strokeWidth={3} />
        </svg>
      </KeyItem>,
    );
  }
  if (items.length === 0) {
    return null;
  }
  return (
    <ul aria-label="Key" className="flex flex-wrap items-center gap-x-4 gap-y-1.5">
      {items}
    </ul>
  );
}

function KeyItem({
  label,
  tone,
  children,
}: {
  label: string;
  tone?: 'forbid';
  children: ReactNode;
}) {
  return (
    <li className="flex items-center gap-1.5">
      {children}
      <span className={clsx('t-label', tone === 'forbid' ? 'text-forbid' : 'text-secondary')}>
        {label}
      </span>
    </li>
  );
}

function TrustGlyph({ mark }: { mark: TrustMark }) {
  return <span className="inline-flex">{TRUST_ICON[mark]}</span>;
}

// ---------------------------------------------------------------- cross-cutting

function CrossCutting({
  graph,
  projection,
  highlight,
  spotlight,
  marks,
  selected,
  onPick,
  onHover,
}: {
  graph: Graph;
  projection: Projection;
  highlight: ReadonlySet<string>;
  spotlight?: Spotlight;
  marks: ReturnType<typeof rollMarks>;
  selected?: string;
  onPick?: (key: string) => void;
  onHover: (key: string | undefined) => void;
}) {
  const highlighting = highlight.size > 0;
  return (
    <div className="flex flex-col gap-4">
      {projection.rail.map((group) => (
        <section key={group.kind} className="flex flex-col gap-1">
          <h2 className="t-caps text-secondary">{kindPlural(group.kind)}</h2>
          <ul className="flex flex-col">
            {group.keys.map((key) => {
              const detail = graph.get(key);
              if (detail === undefined) {
                return null;
              }
              const title = nodeTitle(graph, key);
              const spot = spotlight === undefined ? undefined : spotClass(spotlight, key);
              const essential = spotlight?.essential.has(key) ?? false;
              const faded =
                ((highlighting && !highlight.has(key)) || spot === 'out') && 'opacity-35';
              const fill = spot !== undefined && SPOT_FILL[spot];
              const entityMarks = marks.get(key);
              return (
                <li key={key} className={clsx('relative', faded)}>
                  {essential && (
                    <span
                      aria-hidden
                      className="pointer-events-none absolute inset-0 border-[1.5px] border-ink"
                    />
                  )}
                  <Link
                    to="."
                    search={(prev: unknown) => atMap(shellSearch.parse(prev), key)}
                    resetScroll={false}
                    onClick={(event) => {
                      if (onPick === undefined) {
                        return;
                      }
                      event.preventDefault();
                      onPick(key);
                    }}
                    onPointerEnter={(event) => {
                      if (event.pointerType !== 'touch') {
                        onHover(key);
                      }
                    }}
                    onPointerLeave={(event) => {
                      if (event.pointerType !== 'touch') {
                        onHover(undefined);
                      }
                    }}
                    onFocus={() => onHover(key)}
                    onBlur={() => onHover(undefined)}
                    aria-current={selected === key ? 'true' : undefined}
                    aria-label={[
                      title.text,
                      detail.entity.key.kind,
                      spot === undefined ? undefined : SPOT_ARIA_WORD[spot],
                      essential ? 'essential' : undefined,
                      ...markWords(entityMarks),
                    ]
                      .filter((w) => w !== undefined)
                      .join(',')}
                    title={title.text}
                    className={clsx(
                      'flex h-7 min-w-0 items-center gap-1.5 px-1.5 outline-offset-[-2px] focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:h-10',
                      fill,
                      selected === key &&
                        'underline decoration-accent decoration-[1.5px] underline-offset-[3px]',
                    )}
                  >
                    <KindIcon
                      kind={detail.entity.key.kind}
                      className={spot === undefined ? undefined : SPOT_ICON_INK[spot]}
                    />
                    <span
                      className={clsx('min-w-0 flex-1 truncate', title.mono ? 't-mono' : 't-body')}
                    >
                      {title.text}
                    </span>
                    <Glyphs marks={entityMarks} trust={[]} />
                  </Link>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </div>
  );
}
