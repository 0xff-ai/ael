// `/w/$ws?view=read`: the Document. The whole spec as one continuous editorial document, in the
// navigator's order, at a density (`passage` presets: headline, prose, full), optionally scoped
// to one component and what it owns. The bar over it stays: where the reader is, and those settings.
// The text sets at a reading measure and at one place, whatever stands beside it. The docked pane
// shows the entity the reader is at in full and follows them through the document until it is pinned;
// a click on an entry or a reference shows that one. On a narrow page a click opens it in a sheet.
// `at` is that entity: the document scrolls to it unless the reader is already there.
import { ArrowsOutSimpleIcon, XIcon } from '@phosphor-icons/react';
import { Link, useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useCheckReport, useGraph, useMapReport } from '../../ael/api';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { atDocument, carried, shellSearch } from '../../ael/search';
import { titleOf } from '../../ael/title';
import { RefHandlerProvider } from '../../atoms';
import { Sheet } from '../../chrome/Sheet';
import { itemId, JUMP_MARGIN } from '../../reading/DocItem';
import { sectionId } from '../../reading/DocSection';
import type { Section } from '../../reading/order';
import { orderDocument } from '../../reading/order';
import { ReadingDocument } from '../../reading/ReadingDocument';
import { ContextView, hasMapContext } from '../../review';
import { Document, useShellLayout } from '../document';
import { oneColumn } from '../frame';
import { DocumentBar } from './DocumentBar';
import { EntityInspector } from './EntityView';
import { entryOf, stopsOf, useStop } from './stops';
import { useReading } from './useReading';

/** The workspace's context as the document's first section. */
const CONTEXT: Section = { id: 'context', title: 'Context', items: [], sections: [] };

/** A landing has settled once it has not moved for this many frames. */
const SETTLED = 20;

/**
 * Lands on `id`'s element at once and holds it there while the page settles: its type loads, its
 * figures are measured, the passages above mount. Returns a function that lets go; so does the
 * reader, by any act.
 */
function holdLanding(id: string): () => void {
  const held = new AbortController();
  let frame = 0;
  let still = 0;
  let top: number | undefined;
  const hold = () => {
    const el = document.getElementById(id);
    el?.scrollIntoView({ behavior: 'instant', block: 'start' });
    const now = el?.getBoundingClientRect().top;
    still = now === top && document.fonts.status === 'loaded' ? still + 1 : 0;
    top = now;
    if (still < SETTLED) {
      frame = requestAnimationFrame(hold);
    }
  };
  const letGo = () => {
    cancelAnimationFrame(frame);
    held.abort();
  };
  for (const act of ['wheel', 'touchstart', 'pointerdown', 'keydown']) {
    window.addEventListener(act, letGo, { passive: true, signal: held.signal });
  }
  hold();
  return letGo;
}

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
    let letGo = () => {};
    // After the router has restored the column's scroll, which would otherwise put it back.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        // Arriving with a place, the document opens there at once; from a place in it, it moves.
        if (!arrived.current) {
          arrived.current = true;
          letGo = holdLanding(itemId(at));
          return;
        }
        const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
        document
          .getElementById(itemId(at))
          ?.scrollIntoView({ behavior: reduce ? 'instant' : 'smooth', block: 'start' });
      });
    });
    return () => {
      cancelAnimationFrame(frame);
      letGo();
    };
  }, [at]);
  return (key) => {
    placedHere.current = key;
  };
}

/** The measure of the text. */
const MEASURE = 600;

export function Monograph({ ws, search }: { ws: string; search: ShellSearch }) {
  const graph = useGraph(ws);
  const context = useMapReport(ws)?.context;
  const navigate = useNavigate();
  const order = search.order ?? 'layer';
  const density = search.density ?? 'headline';
  const single = oneColumn(useShellLayout());
  const check = useCheckReport(ws);
  // Ordered once per graph and setting: a new array here re-renders every passage.
  const components = useMemo(
    () => orderDocument(graph, 'component').filter((s) => s.lead !== undefined),
    [graph],
  );
  const leads = useMemo(() => components.flatMap(({ lead }) => lead ?? []), [components]);
  const scoped = components.find(
    (s) => s.lead !== undefined && keyOf(s.lead.entity.key) === search.scope,
  );
  const sections = useMemo(
    () => (scoped === undefined ? orderDocument(graph, order) : [scoped]),
    [graph, order, scoped],
  );
  const opensOnContext = scoped === undefined && hasMapContext(context);
  const outline = useMemo(
    () => (opensOnContext ? [CONTEXT, ...sections] : sections),
    [opensOnContext, sections],
  );

  /** The entity a narrow page's sheet shows. */
  const [sheet, setSheet] = useState<string>();
  const setPlacedHere = useReaderPlace(search.at);
  const bar = useRef<HTMLDivElement>(null);
  const stops = useMemo(() => stopsOf(outline), [outline]);
  const stop = useStop(bar, stops);
  useReading({
    at: search.at,
    reading: stop === undefined ? undefined : entryOf(stop),
    follows: !single && search.spec !== false && search.pin !== true,
    onFollow: (key) => {
      setPlacedHere(key);
      void navigate({
        to: '.',
        search: (prev) => ({ ...shellSearch.parse(prev), at: key }),
        // Reading on is not a step to go back over.
        replace: true,
        resetScroll: false,
      });
    },
  });

  /** Selects an entity and shows it in full. `stay`: it is on screen, so the text does not move. */
  const select = (key: string, stay: boolean) => {
    if (stay && key !== search.at) {
      setPlacedHere(key);
    }
    if (single) {
      setSheet(key);
    }
    void navigate({
      to: '.',
      search: (prev) => atDocument(shellSearch.parse(prev), key),
      replace: key === search.at,
      resetScroll: false,
    });
  };

  return (
    <Document
      label="Document"
      bar={
        <DocumentBar
          ref={bar}
          title={
            scoped?.lead === undefined ? 'Document' : `${titleOf(scoped.lead.entity).text} document`
          }
          stop={stop}
          density={density}
          scope={search.scope}
          components={leads}
        />
      }
    >
      <div
        className={clsx(
          'min-h-[calc(var(--page-height)-var(--page-top))] min-w-0 py-6',
          // Beside the Explorer the icons hang in the air left of the text.
          // The last entry scrolls up to where the inspector follows it.
          single ? 'px-5' : 'pr-6 pb-[calc(var(--page-height)-var(--page-top)-160px)] pl-9',
        )}
      >
        <div className="flex flex-col gap-8" style={{ maxWidth: MEASURE }}>
          {opensOnContext && (
            <div id={sectionId(CONTEXT.id)} className={JUMP_MARGIN}>
              <ContextView context={context} />
            </div>
          )}
          <RefHandlerProvider value={{ open: (key) => select(key, false) }}>
            <ReadingDocument
              graph={graph}
              sections={sections}
              density={density}
              item={single ? 'bullet' : 'hang'}
              check={check}
              selected={search.at}
              onOpen={(key) => select(key, true)}
            />
          </RefHandlerProvider>
        </div>
      </div>
      <EntitySheetOver
        ws={ws}
        detail={!single || sheet === undefined ? undefined : graph.get(sheet)}
        onSelect={(key) => select(key, false)}
        onClose={() => setSheet(undefined)}
      />
    </Document>
  );
}

/** Where there is no room for the pane: the selected entity in a sheet over the text. */
function EntitySheetOver({
  ws,
  detail,
  onSelect,
  onClose,
}: {
  ws: string;
  detail: ShowEntityDetail | undefined;
  onSelect: (key: string) => void;
  onClose: () => void;
}) {
  return (
    <Sheet
      kind="bottom"
      open={detail !== undefined}
      onClose={onClose}
      label={detail === undefined ? 'Entity' : titleOf(detail.entity).text}
    >
      {detail !== undefined && (
        <>
          <div className="flex shrink-0 items-center justify-between px-3 pt-1">
            <Link
              to="/w/$ws/e/$key"
              params={{ ws, key: keyOf(detail.entity.key) }}
              search={(prev: unknown) => carried(shellSearch.parse(prev))}
              className="t-label flex h-10 items-center gap-1.5 px-2 text-secondary hover:text-ink"
            >
              <ArrowsOutSimpleIcon size={14} aria-hidden />
              Open page
            </Link>
            <button
              type="button"
              aria-label="Close"
              title="Close"
              onClick={onClose}
              className="flex size-10 items-center justify-center text-secondary hover:text-ink"
            >
              <XIcon size={16} aria-hidden />
            </button>
          </div>
          <EntityInspector ws={ws} detail={detail} onSelect={onSelect} />
        </>
      )}
    </Sheet>
  );
}
