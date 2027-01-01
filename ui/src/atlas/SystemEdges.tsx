// The system level's relations. At rest, a line for each use and a dashed line from a component to
// each interface it implements. A lit box's lines stand out, and barbed wire fences off what it must
// not use; the boundaries overlay fences every box that something must not use.
import { useMemo } from 'react';
import type { Point } from '../diagrams/geometry';
import { STROKE } from '../diagrams/geometry';
import type { CanvasProps } from './Canvas';
import { BarbedWire, EdgeLine } from './EdgeLine';
import { outlineOf } from './fence';
import type { AtlasEdge } from './projection';

interface Line {
  edge: AtlasEdge;
  /** From `src` to `dst`. */
  points: readonly Point[];
}

/** From a box to the fence around it. */
const FENCE = 4;

const loopPath = (corners: readonly Point[]): string =>
  `${corners.map(({ x, y }, i) => `${i === 0 ? 'M' : 'L'} ${x} ${y}`).join(' ')} Z`;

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
        <EdgeLine
          key={edge.id}
          points={points}
          // The use of an interface is a use.
          rel={edge.rel === 'uses_interface' ? 'uses' : edge.rel}
          paint={paint}
          width={width}
        />
      ))}
    </g>
  );
}

export function SystemEdges({
  canvas,
  anchor,
  forbidden,
}: {
  canvas: CanvasProps;
  /** The selected or hovered node. */
  anchor: string | undefined;
  /** The nodes fenced off. */
  forbidden: readonly string[];
}) {
  const { drawing, highlight, trust } = canvas;
  const { geometry, projection } = drawing;
  const fenced = forbidden.join('\n');
  const resting = useMemo(() => {
    const edges = new Map(projection.edges.map((edge) => [edge.id, edge]));
    return geometry.edges.flatMap(({ id, points }): Line[] => {
      const edge = edges.get(id);
      return edge === undefined ? [] : [{ edge, points }];
    });
  }, [projection, geometry]);
  const fences = useMemo(() => {
    const kept = new Set(fenced.split('\n'));
    return outlineOf(
      geometry.nodes.filter(({ key }) => kept.has(key)).map(({ box }) => box),
      FENCE,
    );
  }, [geometry, fenced]);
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
      {fences.map((corners) => (
        <BarbedWire key={loopPath(corners)} path={loopPath(corners)} paint="forbid" />
      ))}
      <Lines
        lines={unlit}
        paint="rail"
        className={canvas.selected === undefined ? undefined : 'opacity-30'}
      />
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
