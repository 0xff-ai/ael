// The system map's key: what the drawing's strokes, fills and colours mean. The bar under the map
// names those on screen; the key it opens shows a box of this map with its parts named, every line
// of the system level, and the kinds under the facet whose colour they take.
import { Popover } from '@base-ui/react/popover';
import { XIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import type { Graph } from '../../ael/graph';
import type { Layer } from '../../ael/keys';
import { KIND_ORDER, LAYER_ORDER, layerOf } from '../../ael/keys';
import type { Overlay } from '../../ael/search';
import { Anatomy } from '../../atlas/Anatomy';
import type { CanvasProps } from '../../atlas/Canvas';
import { BarbedWire, EdgeLine, REL_LABEL } from '../../atlas/EdgeLine';
import type { Highlight, SpotClass, Spotlight } from '../../atlas/focus';
import { nodeFocus } from '../../atlas/focus';
import type { AtlasDrawing } from '../../atlas/geometry';
import { TRUST_ICON } from '../../atlas/NodeCard';
import type { AtlasEdge, AtlasRel, Projection } from '../../atlas/projection';
import { nodesByKey } from '../../atlas/projection';
import { FacetSwatch, HazardSwatch, KindIcon, kindLabel } from '../../atoms';
import { layerLabel } from '../../atoms/layer';
import { ACTION } from '../../chrome/controls';

interface MapKeyProps {
  graph: Graph;
  drawing: AtlasDrawing;
  /** The edges the overlays keep. */
  edges: readonly AtlasEdge[];
  highlight: Highlight;
  /** The selected entity. */
  at: string | undefined;
  hovered: string | undefined;
  overlays: ReadonlySet<Overlay>;
  spotlight: Spotlight | undefined;
  trust: CanvasProps['trust'];
  marks: CanvasProps['marks'];
  /** A phone: the bar has room for the button alone. */
  stacked: boolean;
}

/** What the key names of what is on screen. */
interface OnScreen {
  rels: readonly AtlasRel[];
  forbids: boolean;
  /** What is forbidden is fenced off, and no line runs to it. */
  fences: boolean;
}

const hasForbids = (projection: Projection): boolean =>
  projection.edges.some((edge) => edge.rel === 'forbids');

/** The relation a line is drawn as: the use of an interface is a use. */
const drawnRel = (rel: AtlasRel): AtlasRel => (rel === 'uses_interface' ? 'uses' : rel);

/**
 * The relations on screen. An interior draws a line for each. At the system level what the lit box
 * must not use is fenced off, and with the boundaries overlay all that is forbidden is.
 */
function onScreen({
  drawing: { projection },
  edges,
  highlight,
  at,
  hovered,
  overlays,
  spotlight,
}: MapKeyProps): OnScreen {
  if (projection.level.kind === 'scope') {
    return {
      rels: [...new Set(edges.map((edge) => edge.rel))],
      forbids: hasForbids(projection),
      fences: false,
    };
  }
  const drawn = projection.edges.filter((edge) => edge.route).map(({ rel }) => drawnRel(rel));
  const anchor = at === undefined ? hovered : projection.standsFor.get(at);
  const own =
    spotlight === undefined && nodeFocus(projection.edges, highlight, anchor).forbids.size > 0;
  const all = overlays.has('boundaries') && at === undefined && hasForbids(projection);
  return {
    rels: Array.from(new Set(drawn)).sort().toReversed(),
    forbids: own || all,
    fences: true,
  };
}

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

function Item({ label, tone, children }: { label: string; tone?: 'forbid'; children: ReactNode }) {
  return (
    <li className="flex items-center gap-1.5">
      {children}
      <span className={clsx('t-label', tone === 'forbid' ? 'text-forbid' : 'text-secondary')}>
        {label}
      </span>
    </li>
  );
}

/** A relation's line, as the drawing's lines run: `both` ways where two boxes use each other. */
function RelLine({ rel, both = false }: { rel: AtlasRel; both?: boolean }) {
  const ends = [
    { x: 1, y: 6 },
    { x: 31, y: 6 },
  ];
  const paint = rel === 'forbids' ? 'forbid' : 'rail';
  return (
    <svg aria-hidden width={32} height={12} className="overflow-visible">
      <EdgeLine points={ends} rel={rel} paint={paint} />
      {both && <EdgeLine points={ends.toReversed()} rel={rel} paint={paint} />}
    </svg>
  );
}

function Fence() {
  return (
    <svg aria-hidden width={32} height={12} className="overflow-visible">
      <BarbedWire path="M 1 6 L 31 6" paint="forbid" />
    </svg>
  );
}

/** The facets whose kinds the map draws. */
function facetsOn(projection: Projection): Layer[] {
  const drawn = new Set(
    nodesByKey(projection.nodes)
      .values()
      .map((node) => layerOf(node.entity.kind)),
  );
  return LAYER_ORDER.filter((facet) => drawn.has(facet));
}

/** What the spotlight, the marks and the trust overlay add to the drawing. */
function addedItems({ spotlight, trust, marks }: MapKeyProps): ReactNode[] {
  const items: ReactNode[] = [];
  if (spotlight !== undefined) {
    for (const cls of ['root', 'kept', 'related'] as const) {
      items.push(
        <Item key={cls} label={SPOT_LABEL[cls]}>
          <span aria-hidden className={clsx('inline-block h-3 w-5', SPOT_SWATCH[cls])} />
        </Item>,
      );
    }
    items.push(
      <Item key="essential" label="essential">
        <span aria-hidden className="inline-block h-3 w-5 border-[1.5px] border-ink p-px">
          <span className="block h-full w-full border border-rail" />
        </span>
      </Item>,
    );
  }
  if (marks.values().some((nodeMarks) => nodeMarks.findings > 0)) {
    items.push(
      <Item key="findings" label="findings">
        <HazardSwatch />
      </Item>,
    );
  }
  for (const trustMark of new Set(trust?.glyphs.values().toArray().flat())) {
    items.push(
      <Item key={trustMark} label={trustMark}>
        <span className="inline-flex">{TRUST_ICON[trustMark]}</span>
      </Item>,
    );
  }
  if (trust !== undefined && trust.crossings.size > 0) {
    items.push(
      <Item key="crossing" label="crosses privilege">
        <svg aria-hidden width={28} height={12}>
          <line x1={1} y1={6} x2={27} y2={6} className="stroke-ink" strokeWidth={3} />
        </svg>
      </Item>,
    );
  }
  return items;
}

/** The relations on screen, a line each. */
function relItems({ rels, forbids, fences }: OnScreen): ReactNode[] {
  const items = rels.map((rel) => (
    <Item key={rel} label={REL_LABEL[rel]} tone={rel === 'forbids' ? 'forbid' : undefined}>
      <RelLine rel={rel} />
    </Item>
  ));
  if (forbids && !rels.includes('forbids')) {
    items.push(
      <Item key="fence" label="forbids" tone="forbid">
        {fences ? <Fence /> : <RelLine rel="forbids" />}
      </Item>,
    );
  }
  return items;
}

/** Every line and border the system level can draw. */
const SYSTEM_ITEMS: readonly ReactNode[] = [
  <Item key="uses" label="uses">
    <RelLine rel="uses" />
  </Item>,
  <Item key="implements" label="implements">
    <RelLine rel="implements" />
  </Item>,
  <Item key="mutual" label="use each other">
    <RelLine rel="uses" both />
  </Item>,
  <Item key="fence" label="forbids" tone="forbid">
    <Fence />
  </Item>,
  <Item key="external" label="external">
    <span aria-hidden className="inline-block h-3 w-5 border border-rail border-dashed" />
  </Item>,
];

/** The room for a box and the names of its parts, on a desktop and on a phone. */
const FIGURE_W = { wide: 452, narrow: 304 } as const;

/** The key on the bar: what is on screen, and the button that opens the whole key. */
export function MapKey(props: MapKeyProps) {
  const { graph, drawing, stacked } = props;
  const { projection } = drawing;
  const ofSystem = projection.level.kind === 'system';
  const relations = relItems(onScreen(props));
  const added = addedItems(props);
  return (
    <>
      {!stacked && (
        <ul
          aria-label="On the map"
          className="hidden shrink-0 items-center gap-x-4 @min-[720px]:flex"
        >
          {facetsOn(projection).map((facet) => (
            <Item key={facet} label={layerLabel(facet)}>
              <FacetSwatch facet={facet} />
            </Item>
          ))}
          {relations}
          {added}
        </ul>
      )}
      <Popover.Root>
        <Popover.Trigger
          className={clsx(
            ACTION,
            'shrink-0 data-popup-open:bg-invert data-popup-open:text-on-invert pointer-coarse:h-7',
          )}
        >
          Key
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Positioner
            side="top"
            align="end"
            sideOffset={8}
            collisionPadding={12}
            className="z-40"
          >
            <Popover.Popup className="surface-popup motion-popup">
              {/* The scroller stands inside: its fade is an animation the popup would wait for. */}
              <div className="flex max-h-(--available-height) max-w-(--available-width) flex-col overflow-y-auto overscroll-contain">
                <header className="flex h-9 shrink-0 items-center justify-between border-resting border-b bg-panel pr-1.5 pl-3">
                  <Popover.Title className="t-strong">Key</Popover.Title>
                  <Popover.Close
                    aria-label="Close key"
                    title="Close key"
                    className="touch-hit flex size-6 items-center justify-center text-secondary hover:text-ink"
                  >
                    <XIcon size={14} aria-hidden />
                  </Popover.Close>
                </header>
                {ofSystem && (
                  <div className="border-resting border-b bg-ground px-4 py-3">
                    <Anatomy
                      graph={graph}
                      projection={projection}
                      width={stacked ? FIGURE_W.narrow : FIGURE_W.wide}
                    />
                  </div>
                )}
                <ul
                  aria-label="Lines and marks"
                  className="flex flex-wrap items-center gap-x-4 gap-y-1.5 border-resting border-b px-4 py-2.5"
                >
                  {ofSystem ? SYSTEM_ITEMS : relations}
                  {added}
                </ul>
                <dl className="grid grid-cols-[auto_1fr] items-start gap-x-4 gap-y-1 px-4 py-2.5">
                  {LAYER_ORDER.map((facet) => (
                    <div key={facet} className="contents">
                      <dt className="t-label flex items-center gap-1.5 text-ink">
                        <FacetSwatch facet={facet} />
                        {layerLabel(facet)}
                      </dt>
                      <dd className="flex flex-wrap gap-x-3.5 gap-y-1">
                        {KIND_ORDER.filter((kind) => layerOf(kind) === facet).map((kind) => (
                          <span key={kind} className="t-label flex items-center gap-1">
                            <KindIcon kind={kind} />
                            {kindLabel(kind)}
                          </span>
                        ))}
                      </dd>
                    </div>
                  ))}
                </dl>
              </div>
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </>
  );
}
