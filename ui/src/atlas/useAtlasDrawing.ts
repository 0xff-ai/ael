// The atlas drawing for a projection, kept current as ELK lays out each new one.
import { useEffect, useMemo, useState } from 'react';
import type { Graph } from '../ael/graph';
import { useMeasure, warmMeasure } from '../diagrams/measure';
import { warmElk } from './elk';
import type { AtlasDrawing } from './geometry';
import { scopeDrawing } from './geometry';
import type { Projection } from './projection';
import { SystemDrawings } from './systemDrawing';

/**
 * Starts what drawing the map waits for, its fonts and ELK, alongside the workspace's data rather
 * than after it: the System Map's route calls this as it begins to load.
 */
export function warmAtlas(): void {
  warmMeasure();
  warmElk();
}

/** The room a system is laid out for where the caller names none. */
const AREA = { w: 1200, h: 800 } as const;

/**
 * The drawing of `projection`, once the fonts are measured and ELK has laid it out. The system
 * level takes the layout that reads best in `area`, and waits for an area of some size. While a new
 * projection is laid out the last drawing stays (with its own projection), so the canvas never
 * blanks.
 */
export function useAtlasDrawing(
  projection: Projection,
  graph: Graph,
  { w, h }: { w: number; h: number } = AREA,
): AtlasDrawing | null {
  const measure = useMeasure();
  const draw = useMemo(() => {
    if (measure === null) {
      return undefined;
    }
    if (projection.level.kind === 'scope') {
      return once(() => scopeDrawing(projection, graph, measure));
    }
    const drawings = new SystemDrawings(projection, graph, measure);
    return (area: { w: number; h: number }) => drawings.drawingFor(area);
  }, [projection, graph, measure]);
  const [drawing, setDrawing] = useState<AtlasDrawing | null>(null);
  useEffect(() => {
    if (draw === undefined || w <= 0 || h <= 0) {
      return;
    }
    let live = true;
    void draw({ w, h }).then((next) => {
      if (live) {
        setDrawing((last) => (isSame(last, next) ? last : next));
      }
    });
    return () => {
      live = false;
    };
  }, [draw, w, h]);
  return drawing;
}

/** `make`, called at most once. */
function once<Made>(make: () => Made): () => Made {
  let made: { value: Made } | undefined;
  return () => {
    made ??= { value: make() };
    return made.value;
  };
}

/** Whether a resize led to the drawing already shown. */
const isSame = (last: AtlasDrawing | null, next: AtlasDrawing): boolean =>
  last?.projection === next.projection && last.geometry.nodes === next.geometry.nodes;
