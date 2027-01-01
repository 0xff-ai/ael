// The system level's relations. At rest, a line for each use and a dashed line from a component to
// each interface it implements. A lit box's lines stand out, and each of its uses that a longer path
// implies gets a fainter line.
import type { Avoid } from 'libavoid-js';
import { useEffect, useMemo, useState } from 'react';
import type { Point } from '../diagrams/geometry';
import { STROKE } from '../diagrams/geometry';
import type { CanvasProps } from './Canvas';
import { EdgeLine } from './EdgeLine';
import { impliedLines, loadAvoid } from './impliedLines';
import type { AtlasEdge } from './projection';

interface Line {
  edge: AtlasEdge;
  /** From `src` to `dst`. */
  points: readonly Point[];
}

function Lines({
  lines,
  paint,
  width = STROKE,
  className,
}: {
  lines: readonly Line[];
  paint: 'ink' | 'rail';
  width?: number;
  /** An opacity applies to the lines as one, so it stays even where they share a course. */
  className?: string;
}) {
  return (
    <g className={className}>
      {lines.map(({ edge, points }) => (
        <g key={edge.id} data-edge={edge.id}>
          <EdgeLine
            points={points}
            // The use of an interface is a use.
            rel={edge.rel === 'uses_interface' ? 'uses' : edge.rel}
            paint={paint}
            width={width}
          />
        </g>
      ))}
    </g>
  );
}

/** The router of the implied lines, once it has loaded. */
function useAvoid(): Avoid | undefined {
  const [avoid, setAvoid] = useState<Avoid>();
  useEffect(() => {
    void loadAvoid().then((loaded) => setAvoid(loaded));
  }, []);
  return avoid;
}

/** `edges` with the lines of `routes`, by edge id. */
const linesOf = (
  edges: readonly AtlasEdge[],
  routes: ReadonlyMap<string, readonly Point[]>,
): Line[] =>
  edges.flatMap((edge) => {
    const points = routes.get(edge.id);
    return points === undefined ? [] : [{ edge, points }];
  });

export function SystemEdges({
  canvas,
  anchor,
}: {
  canvas: CanvasProps;
  /** The selected or hovered node. */
  anchor: string | undefined;
}) {
  const { drawing, highlight, trust } = canvas;
  const { geometry, projection } = drawing;
  const avoid = useAvoid();
  const resting = useMemo(
    () => linesOf(projection.edges, new Map(geometry.edges.map(({ id, points }) => [id, points]))),
    [projection, geometry],
  );
  const implied = useMemo(() => {
    const lit = projection.edges.filter(({ id, route }) => !route && highlight.edges.has(id));
    return avoid === undefined || lit.length === 0
      ? []
      : linesOf(lit, impliedLines(avoid, geometry, lit));
  }, [avoid, projection, geometry, highlight]);
  const crossings = trust?.crossings ?? new Set<string>();
  const crossing = resting.filter(({ edge }) => crossings.has(edge.id));
  const inside = resting.filter(
    ({ edge }) => highlight.edges.has(edge.id) && !crossings.has(edge.id),
  );
  const unlit = resting.filter(
    ({ edge }) => !highlight.edges.has(edge.id) && !crossings.has(edge.id),
  );
  return (
    <svg
      aria-hidden
      width={geometry.width}
      height={geometry.height}
      className="pointer-events-none absolute top-0 left-0 overflow-visible"
    >
      <Lines
        lines={unlit}
        paint="rail"
        className={canvas.selected === undefined ? undefined : 'opacity-30'}
      />
      <Lines lines={implied} paint="ink" className="opacity-40" />
      <Lines
        lines={inside.filter(({ edge }) => edge.dst === anchor)}
        paint="ink"
        className="opacity-60"
      />
      <Lines lines={inside.filter(({ edge }) => edge.dst !== anchor)} paint="ink" />
      <Lines lines={crossing} paint="ink" width={STROKE * 2} />
    </svg>
  );
}
