// `/w/$ws?view=read`: the Document. The whole spec as one continuous editorial document, in the
// navigator's order, at a density (`passage` presets: headline, prose, full), optionally scoped
// to one component and what it owns. Its prose sets in Inter Variable at a reading measure; a
// reference opens its entity in place, below (`reading/Inline`). Beside it, on a wide page, the
// Tufte margin: quiet at rest, it shows the grounding of whatever entity, reference or anchor is
// under the pointer or the focus, level with it; a title click, cmd/ctrl-click or the pin keeps
// one there until unpinned (the same click again, the pin, or Esc). Narrower, a title opens that
// grounding in a sheet. `at` is the reader's place: the document scrolls to it unless the reader
// just put it there.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { Link, useNavigate } from '@tanstack/react-router';
import type { ComponentProps, MouseEvent, RefObject } from 'react';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useCheckReport, useGraph, useMapReport } from '../../ael/api';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { atDocument, shellSearch } from '../../ael/search';
import { titleOf } from '../../ael/title';
import { RefHandlerProvider } from '../../atoms';
import { Choice } from '../../chrome/Choice';
import { SEGMENT, SEGMENTS, SWITCH_NAME } from '../../chrome/controls';
import { Sheet } from '../../chrome/Sheet';
import type { Density } from '../../document/fields';
import { DENSITIES } from '../../document/fields';
import { GroundingCard } from '../../document/Grounding';
import type { ItemStyle } from '../../reading/DocItem';
import { itemId } from '../../reading/DocItem';
import type { Section } from '../../reading/order';
import { orderDocument } from '../../reading/order';
import { ReadingDocument } from '../../reading/ReadingDocument';
import { ContextView } from '../../review';
import { Document, SubjectHeader, useSetSearch, useShellLayout } from '../document';
import { oneColumn } from '../frame';
import { GAP, MARGIN_AT, spreadOf, TEXT } from './spread';
import type { Shown } from './useMargin';
import { entityAt, useConnector, useMarginEntity } from './useMargin';

const DENSITY_LABEL: Record<Density, string> = {
  headline: 'Headline',
  prose: 'Prose',
  full: 'Full',
};

/**
 * Scrolls to `at`, the reader's place, when it arrives from elsewhere (the map, the Explorer, a
 * jump). Returns a function that declares a place set here, which is left alone.
 */
function useReaderPlace(at: string | undefined): (key: string) => void {
  const placedHere = useRef<string>(undefined);
  const arrived = useRef(false);
  useEffect(() => {
    if (at === undefined) {
      return;
    }
    if (placedHere.current === at) {
      placedHere.current = undefined;
      return;
    }
    // Arriving with a place, the document opens there at once; after the router has restored
    // the column's scroll, which would otherwise put it back at the top.
    const first = !arrived.current;
    arrived.current = true;
    const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() =>
        document
          .getElementById(itemId(at))
          ?.scrollIntoView({ behavior: first || reduce ? 'instant' : 'smooth', block: 'start' }),
      );
    });
    return () => cancelAnimationFrame(frame);
  }, [at]);
  return (key) => {
    placedHere.current = key;
  };
}

export function Monograph({ ws, search }: { ws: string; search: ShellSearch }) {
  const graph = useGraph(ws);
  const map = useMapReport(ws);
  const navigate = useNavigate();
  const order = search.order ?? 'layer';
  const density = search.density ?? 'prose';
  const single = oneColumn(useShellLayout());
  const item: ItemStyle = single ? 'bullet' : 'hang';
  const check = useCheckReport(ws);
  // Ordered once per graph and setting: a new array here re-renders every passage.
  const components = useMemo(
    () => orderDocument(graph, 'component').filter((s) => s.lead !== undefined),
    [graph],
  );
  const scoped = components.find(
    (s) => s.lead !== undefined && keyOf(s.lead.entity.key) === search.scope,
  );
  const sections = useMemo(
    () => (scoped === undefined ? orderDocument(graph, order) : [scoped]),
    [graph, order, scoped],
  );

  const rootRef = useRef<HTMLDivElement>(null);
  const width = useWidth(rootRef);
  const dockedSpec = !single && search.spec !== false;
  const margin = !single && !dockedSpec && width >= MARGIN_AT;
  const spread = spreadOf(width, margin);
  const { shown, pinned, setPin, togglePin, tracking } = useMarginEntity(margin);
  const { columnRef, paneRef, wireRef } = useConnector(rootRef, shown, margin);
  const [sheet, setSheet] = useState<string>();
  const setPlacedHere = useReaderPlace(search.at);

  const place = (key: string) => {
    setPlacedHere(key);
    void navigate({
      to: '.',
      search: (prev) => ({
        ...atDocument(shellSearch.parse(prev), key),
        ...(!single && { spec: undefined }),
      }),
      replace: true,
      resetScroll: false,
    });
  };
  const pinAt = (next: Shown) => {
    if (single) {
      setSheet(next.key);
    } else if (margin) {
      togglePin(next);
    }
  };
  // Cmd/ctrl-click on a reference pins it in the margin instead of opening a tab.
  const onClickCapture = (event: MouseEvent) => {
    if (!(event.metaKey || event.ctrlKey) || !(event.target instanceof Element)) {
      return;
    }
    const hit = event.target.closest('[data-margin]') === null ? entityAt(event.target) : undefined;
    if (hit === undefined) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    pinAt(hit);
  };
  const shownDetail = shown === undefined ? undefined : graph.get(shown.key);
  // A reference in the margin or the sheet moves the reader's place to it.
  const moveTo = {
    open: (key: string) => {
      setSheet(undefined);
      setPin(undefined);
      void navigate({
        to: '.',
        search: (prev) => atDocument(shellSearch.parse(prev), key),
        resetScroll: false,
      });
      return true;
    },
    peek: false,
  };

  return (
    <Document label="Document">
      {/* biome-ignore lint/a11y/noStaticElementInteractions: delegated hover and focus tracking; every control inside is its own button or link */}
      <div
        ref={rootRef}
        className="relative flex min-w-0"
        style={single ? undefined : { paddingLeft: spread.left }}
        onPointerOver={tracking.onPointerOver}
        onPointerLeave={tracking.onPointerLeave}
        onFocus={tracking.onFocus}
        onClickCapture={onClickCapture}
      >
        <div
          className={single ? 'min-w-0 flex-1 px-5' : 'min-w-0 max-w-full shrink-0'}
          style={
            single
              ? undefined
              : { width: spread.text + (margin ? GAP : 0), paddingRight: margin ? GAP : 0 }
          }
        >
          <div
            ref={columnRef}
            className="reading mx-auto flex flex-col gap-8"
            style={{ maxWidth: single ? TEXT.max : spread.text }}
          >
            <DocumentHeader
              scoped={scoped}
              components={components}
              density={density}
              scope={search.scope}
            />
            {scoped === undefined && <ContextView context={map?.context} />}
            <ReadingDocument
              graph={graph}
              sections={sections}
              density={density}
              item={item}
              check={check}
              selected={search.at}
              incoming={!margin}
              onOpen={(key) => {
                place(key);
                pinAt({ key, el: document.getElementById(itemId(key)) });
              }}
            />
          </div>
        </div>
        {margin && (
          <aside
            aria-label="Margin"
            data-margin
            className="relative shrink-0 border-resting border-l"
            style={{ width: spread.margin }}
          >
            {/* Top-anchored: the grounding reads from the top of the view, clear of the
                column's fade, and the connector carries the eye from the passage to it. */}
            <div
              ref={paneRef}
              className="sticky top-12 max-h-[calc(100dvh-172px)] overflow-y-auto px-5 pb-6"
            >
              {shownDetail !== undefined && shown !== undefined && (
                <RefHandlerProvider value={moveTo}>
                  <GroundingCard
                    key={shown.key}
                    detail={shownDetail}
                    pinned={pinned}
                    onPin={(on) => (on ? setPin(shown) : setPin(undefined))}
                  />
                </RefHandlerProvider>
              )}
            </div>
          </aside>
        )}
        {margin && <Connector pathRef={wireRef} />}
      </div>
      <GroundingSheet
        detail={sheet === undefined ? undefined : graph.get(sheet)}
        moveTo={moveTo}
        onClose={() => setSheet(undefined)}
      />
    </Document>
  );
}

/** The Document's hidden title, and the controls for its density and scope. */
function DocumentHeader({
  scoped,
  components,
  density,
  scope,
}: {
  /** The component the document is scoped to. */
  scoped: Section | undefined;
  components: readonly Section[];
  density: Density;
  scope: string | undefined;
}) {
  const set = useSetSearch();
  return (
    <SubjectHeader
      quiet
      title={
        scoped?.lead === undefined ? 'Document' : `${titleOf(scoped.lead.entity).text} document`
      }
    >
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
        <span className="flex items-center">
          <span className={SWITCH_NAME}>Density</span>
          <ToggleGroup
            aria-label="Density"
            value={[density]}
            onValueChange={(value) => {
              const next = DENSITIES.find((d) => d === value[0]);
              if (next !== undefined) {
                set({ density: next === 'prose' ? undefined : next });
              }
            }}
            className={SEGMENTS}
          >
            {DENSITIES.map((densityOption) => (
              <Toggle key={densityOption} value={densityOption} className={SEGMENT}>
                {DENSITY_LABEL[densityOption]}
              </Toggle>
            ))}
          </ToggleGroup>
        </span>
        <Choice
          label="Scope"
          value={scope ?? ''}
          width="w-[240px]"
          items={[
            { value: '', label: 'Every component' },
            ...components.flatMap(({ lead }) =>
              lead === undefined
                ? []
                : [{ value: keyOf(lead.entity.key), label: titleOf(lead.entity).text }],
            ),
          ]}
          onChange={(v) => set({ scope: v === '' ? undefined : v })}
        />
        {scope !== undefined && (
          <Link
            to="."
            search={(prev) => ({ ...shellSearch.parse(prev), scope: undefined })}
            className="t-label text-secondary hover:text-ink"
          >
            Clear scope
          </Link>
        )}
      </div>
    </SubjectHeader>
  );
}

/** The line from the text to the margin's card; `useConnector` draws it. */
function Connector({ pathRef }: { pathRef: RefObject<SVGPathElement | null> }) {
  return (
    <svg aria-hidden className="pointer-events-none absolute inset-0 size-full overflow-visible">
      <path
        ref={pathRef}
        data-connector
        fill="none"
        stroke="var(--ael-tertiary)"
        strokeOpacity={0.55}
        strokeWidth={1}
        shapeRendering="crispEdges"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}

/** Where there is no room for the margin: the grounding of an entity, open while there is one. */
function GroundingSheet({
  detail,
  moveTo,
  onClose,
}: {
  detail: ShowEntityDetail | undefined;
  moveTo: ComponentProps<typeof RefHandlerProvider>['value'];
  onClose: () => void;
}) {
  return (
    <Sheet
      kind="bottom"
      open={detail !== undefined}
      onClose={onClose}
      label={detail === undefined ? 'Grounding' : `${titleOf(detail.entity).text} grounding`}
    >
      {detail !== undefined && (
        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain px-5 py-4">
          <RefHandlerProvider value={moveTo}>
            <GroundingCard detail={detail} pinned onPin={onClose} onClose={onClose} />
          </RefHandlerProvider>
        </div>
      )}
    </Sheet>
  );
}

/** An element's content width, kept current. */
function useWidth(ref: RefObject<HTMLElement | null>): number {
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) {
      return;
    }
    const read = () => setW(el.clientWidth);
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  return w;
}
