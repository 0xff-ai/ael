// One box of the map with its parts named, for the map's key: a box of the system it shows, drawn
// as the map draws it, and a line from the name of each part to that part.
import type { Graph } from '../ael/graph';
import type { Point } from '../diagrams/geometry';
import { useMeasure } from '../diagrams/measure';
import type { CanvasProps } from './Canvas';
import { NO_HIGHLIGHT, nodeFocus } from './focus';
import type { Projection } from './projection';
import { nodesByKey } from './projection';
import { SystemNodes } from './SystemNodes';
import type { BoxPart } from './systemDrawing';
import { boxAnatomy } from './systemDrawing';

/** The names at the left of the box, and the bands of names above and below it. */
const LANE = 80;
const BAND = 32;
/** From a name to the line that leaves it, and how far that runs before it meets the box. */
const GAP = 6;
const LEAD = 14;
/** A name's line box, `t-label`. */
const LINE = 20;

const NAME: Record<BoxPart, { text: string; side: 'left' | 'above' | 'below' }> = {
  kind: { text: 'Kind', side: 'left' },
  name: { text: 'Name', side: 'above' },
  inside: { text: 'Inside', side: 'left' },
  statement: { text: 'Statement', side: 'left' },
  open: { text: 'Open', side: 'below' },
};

const NOTHING = () => undefined;
const NO_EVENTS = { onHover: NOTHING, onMove: NOTHING, onReveal: NOTHING };
const NO_FOCUS = nodeFocus([], NO_HIGHLIGHT, undefined);

/** Where a part's name stands, and where its line leaves the name. */
function named(side: 'left' | 'above' | 'below', at: Point, height: number) {
  switch (side) {
    case 'left':
      return {
        style: { right: `calc(100% - ${LANE - LEAD - GAP}px)`, top: at.y - LINE / 2 },
        from: { x: LANE - LEAD, y: at.y },
      };
    case 'above':
      return {
        style: { left: at.x, top: 0, transform: 'translateX(-50%)' },
        from: { x: at.x, y: LINE },
      };
    case 'below':
      return {
        style: { left: at.x, top: height - LINE, transform: 'translateX(-50%)' },
        from: { x: at.x, y: height - LINE },
      };
  }
}

export function Anatomy({
  graph,
  projection,
  width,
}: {
  graph: Graph;
  projection: Projection;
  /** The room for the box and the names at its left. */
  width: number;
}) {
  const measure = useMeasure();
  const anatomy =
    measure === null ? undefined : boxAnatomy(projection, graph, measure, width - LANE);
  if (anatomy === undefined) {
    return null;
  }
  const { drawing } = anatomy;
  const { geometry } = drawing;
  const sides = new Set([...anatomy.parts.keys()].map((part) => NAME[part].side));
  const top = sides.has('above') ? BAND : 0;
  const height = top + geometry.height + (sides.has('below') ? BAND : 0);
  const parts = [...anatomy.parts].map(([part, { x, y }]) => {
    const at = { x: LANE + x, y: top + y };
    const { text, side } = NAME[part];
    return { part, text, at, ...named(side, at, height) };
  });
  const canvas: CanvasProps = {
    graph,
    drawing,
    edges: [],
    highlight: NO_HIGHLIGHT,
    steps: false,
    marks: new Map(),
    onHover: NOTHING,
    onSelect: NOTHING,
    onDrill: NOTHING,
    onToggle: NOTHING,
    label: '',
  };
  return (
    <figure aria-label="Parts of a box" className="relative" style={{ width, height }}>
      <div
        inert
        className="absolute"
        style={{ left: LANE, top, width: geometry.width, height: geometry.height }}
      >
        <SystemNodes
          canvas={canvas}
          atlasNodes={nodesByKey(projection.nodes)}
          focus={NO_FOCUS}
          hovered={undefined}
          fading={false}
          events={NO_EVENTS}
        />
      </div>
      <svg
        aria-hidden
        width={width}
        height={height}
        className="pointer-events-none absolute inset-0"
      >
        {parts.map(({ part, at, from }) => (
          <g key={part}>
            <line x1={from.x} y1={from.y} x2={at.x} y2={at.y} className="stroke-secondary" />
            <circle cx={at.x} cy={at.y} r={2} className="fill-secondary" />
          </g>
        ))}
      </svg>
      {parts.map(({ part, text, style }) => (
        <span key={part} className="t-label absolute whitespace-nowrap text-ink" style={style}>
          {text}
        </span>
      ))}
    </figure>
  );
}
