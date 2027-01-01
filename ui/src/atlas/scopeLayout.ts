// A scoped level's layout: one component's interior in a frame, and its stubs outside it.
import { compareCodeUnits } from '../ael/keys';
import type { AtlasGeometry, ElkOptions, LayoutBox, LayoutLink } from './elk';
import { runElk } from './elk';

// Spacing, in CSS px.
const MARGIN = 8;
/** The frame's title band, above its first rank. */
export const FRAME_HEAD = 28;
const INSET = 12;
const FRAME = '\u0000frame';

const padding = (top: number, side: number) =>
  `[top=${top},left=${side},bottom=${side},right=${side}]`;

const OPTIONS: ElkOptions = {
  'elk.layered.crossingMinimization.strategy': 'LAYER_SWEEP',
  'elk.layered.nodePlacement.strategy': 'BRANDES_KOEPF',
  'elk.spacing.nodeNode': '20',
  'elk.layered.spacing.nodeNodeBetweenLayers': '40',
  'elk.spacing.edgeNode': '14',
  'elk.spacing.edgeEdge': '10',
  'elk.layered.spacing.edgeNodeBetweenLayers': '12',
  'elk.layered.spacing.edgeEdgeBetweenLayers': '8',
  'elk.spacing.componentComponent': '36',
  'elk.aspectRatio': '1.4',
  'elk.padding': padding(MARGIN, MARGIN),
  'elk.randomSeed': '1',
  // Edges into one node share their last run: fewer channels between ranks.
  'elk.layered.mergeEdges': 'true',
};
const FRAME_OPTIONS: ElkOptions = {
  'elk.padding': padding(FRAME_HEAD + INSET, INSET + 8),
};

export interface ScopeBox {
  key: string;
  w: number;
  h: number;
  /** Outside the scoped component: left out of its frame. */
  side: boolean;
}

interface ScopeLink extends LayoutLink {
  /** The endpoint drawn above the other; absent: the link runs from `src` down to `dst`. */
  upper?: string;
}

/** The same boxes and links, in any order, give the same geometry. */
export async function layoutScope(input: {
  nodes: readonly ScopeBox[];
  links: readonly ScopeLink[];
}): Promise<AtlasGeometry> {
  const nodes = input.nodes.toSorted((a, b) => compareCodeUnits(a.key, b.key));
  const links = input.links.toSorted((a, b) => compareCodeUnits(a.id, b.id));
  const boxOf = ({ key, w, h }: ScopeBox): LayoutBox => ({ key, w, h, members: [] });
  const main = nodes.filter((node) => !node.side).map(boxOf);
  const stubs = nodes.filter((node) => node.side).map(boxOf);
  // ELK runs each edge from its source down to its target: the upper end is the source.
  const reversed = new Set(links.filter(({ dst, upper }) => upper === dst).map(({ id }) => id));
  const out = await runElk(
    {
      boxes: main.length === 0 ? stubs : [{ key: FRAME, w: 0, h: 0, members: main }, ...stubs],
      links: links.map(({ id, src, dst }) =>
        reversed.has(id) ? { id, src: dst, dst: src } : { id, src, dst },
      ),
    },
    OPTIONS,
    () => FRAME_OPTIONS,
  );
  return {
    width: Math.ceil(out.width),
    height: Math.ceil(out.height),
    nodes: nodes.flatMap(({ key, side }) => {
      const box = out.boxes.get(key);
      return box === undefined ? [] : [{ key, box, side }];
    }),
    edges: links.flatMap(({ id }) => {
      const points = out.lines.get(id);
      return points === undefined
        ? []
        : [{ id, points: reversed.has(id) ? points.toReversed() : points }];
    }),
    frame: out.boxes.get(FRAME),
  };
}
