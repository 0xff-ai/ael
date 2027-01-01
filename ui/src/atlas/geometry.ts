// What a drawing of the map holds, whichever level it draws, and the drawing of a scoped level:
// each node's card sized from its measured text, then laid out by ELK. A card's title wraps to two
// lines at most within a capped width, so a long title widens no rank. Mark and trust glyphs sit on
// the card's corner, so what overlays and marks add never changes a size.
import type { Graph } from '../ael/graph';
import { titleOf } from '../ael/title';
// From its module, not the `../atoms` barrel, which loads the search schemas (see `Canvas.tsx`).
import { kindLabel } from '../atoms/layer';
import type { Measure, TypeRole } from '../diagrams/measure';
import type { AtlasGeometry } from './elk';
import type { AtlasNode, Projection } from './projection';
import type { ScopeBox } from './scopeLayout';
import { layoutScope } from './scopeLayout';

const CARD = {
  padX: 10,
  padY: 5,
  /** Both sides' 1.5px border. */
  border: 3,
  icon: 14,
  gap: 6,
  /** A title or owner line. */
  line: 18,
  /** A title wraps past this width, and its second line truncates there. */
  text: 136,
} as const;

/** An expand, collapse or drill button. */
const BUTTON = 28;

/** A node's title as drawn: the entity's title, or its key when it is not in the graph. */
export function nodeTitle(graph: Graph, key: string): { text: string; mono: boolean } {
  const detail = graph.get(key);
  return detail === undefined ? { text: key, mono: true } : titleOf(detail.entity);
}

/** What a card shows, laid out: its title's lines, optional owner, and kind label on mixed maps. */
export interface Card {
  lines: string[];
  mono: boolean;
  /** Scoped level: the child component owning the node, above its title. */
  owner?: string;
  /** A scoped level that mixes kinds: the kind in words above the title. */
  kind?: string;
  /** The system level: what its card shows besides the title. */
  tile?: Tile;
}

/** What a card of the system level shows besides its title. */
interface Tile {
  /** The entity's whole title, where `lines` holds a shortened one. */
  title: string;
  /** Outside the system: an external dependency. */
  external: boolean;
  /** The statement below the title, where the map has the room for every one. */
  statement?: string;
}

/**
 * `text` broken into at most two lines no wider than `max`, at spaces and at code segment
 * boundaries (`_`, `/`, `.`, `:`, `-`). The second line takes the rest (it truncates).
 */
function wrapTitle(text: string, role: TypeRole, measure: Measure, max: number): string[] {
  if (measure(text, role) <= max) {
    return [text];
  }
  const tokens = text.split(/(?<=[\s_/.:-])/);
  let first = '';
  let i = 0;
  for (const token of tokens) {
    const next = first + token;
    if (first !== '' && measure(next.trimEnd(), role) > max) {
      break;
    }
    first = next;
    i++;
  }
  const rest = tokens.slice(i).join('');
  return rest === '' ? [first.trimEnd()] : [first.trimEnd(), rest];
}

/** How many components a container holds. */
export const partsText = (parts: number): string =>
  parts === 1 ? '1 component' : `${parts} components`;

/** What a closed container holds, and how many components it uses and forbids, in words. */
export function factsOf(node: AtlasNode): { text: string; forbids?: true }[] {
  if (node.parts === undefined) {
    return [];
  }
  const { uses = 0, forbids = 0 } = node.rolled ?? {};
  return [
    { text: partsText(node.parts) },
    ...(uses > 0 ? [{ text: `uses ${uses}` }] : []),
    ...(forbids > 0 ? [{ text: `forbids ${forbids}`, forbids: true as const }] : []),
  ];
}

/** Between two facts. */
const FACT_GAP = 10;

/** The width of a closed container's facts. */
export const factsWidth = (node: AtlasNode, measure: Measure): number =>
  factsOf(node).reduce(
    (width, { text }, i) => width + (i > 0 ? FACT_GAP : 0) + measure(text, 'note'),
    0,
  );

/**
 * The width of a node's buttons: expand or collapse a container, and on an open container's title,
 * drill into its interior (a card drills from the map card, or a double click).
 */
export function controlsOf(node: AtlasNode): number {
  if (node.open === true) {
    return BUTTON * (node.interior ? 2 : 1);
  }
  return node.parts === undefined ? 0 : BUTTON;
}

function cardOf(graph: Graph, node: AtlasNode, measure: Measure, mixed: boolean): Card {
  const title = nodeTitle(graph, node.key);
  return {
    lines: wrapTitle(title.text, title.mono ? 'mono' : 'strong', measure, CARD.text),
    mono: title.mono,
    owner: node.owner === undefined ? undefined : nodeTitle(graph, node.owner).text,
    kind: mixed ? kindLabel(node.entity.kind) : undefined,
  };
}

/** The box of a scoped level's card. Its titles and owners wrap or truncate at the cap. */
function boxOf(node: AtlasNode, card: Card, measure: Measure): ScopeBox {
  const role: TypeRole = card.mono ? 'mono' : 'strong';
  const kicker = [card.kind, card.owner].filter((word) => word !== undefined).join(' / ');
  const text = Math.max(...card.lines.map((line) => measure(line, role)), measure(kicker, 'note'));
  const lines = card.lines.length + (kicker === '' ? 0 : 1);
  return {
    key: node.key,
    w: Math.ceil(CARD.border + CARD.padX * 2 + CARD.icon + CARD.gap + Math.min(CARD.text, text)),
    h: CARD.border + CARD.padY * 2 + CARD.line * lines,
    side: node.stub,
  };
}

/** One projection drawn: its geometry and the cards the layout sized. */
export interface AtlasDrawing {
  projection: Projection;
  geometry: AtlasGeometry;
  cards: ReadonlyMap<string, Card>;
}

/** The drawing of a scoped level. */
export async function scopeDrawing(
  projection: Projection,
  graph: Graph,
  measure: Measure,
): Promise<AtlasDrawing> {
  const mixed = new Set(projection.nodes.map((node) => node.entity.kind)).size > 1;
  const cards = new Map(
    projection.nodes.map((node) => [node.key, cardOf(graph, node, measure, mixed)]),
  );
  const geometry = await layoutScope({
    nodes: projection.nodes.flatMap((node) => {
      const card = cards.get(node.key);
      return card === undefined ? [] : [boxOf(node, card, measure)];
    }),
    // The resting skeleton is laid out; the rest is drawn only while an end is lit.
    links: projection.edges.filter((edge) => edge.route),
  });
  return { projection, geometry, cards };
}
