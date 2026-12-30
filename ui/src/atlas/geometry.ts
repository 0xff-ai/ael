// The atlas drawing for one projection: each node's card sized from its measured text, then the
// ELK layout. A card's title wraps to two lines at most within a capped width, so a long title
// widens no rank; a closed container adds a line of facts (its parts, what it uses and forbids);
// an open container is a header above its members. Mark and trust glyphs sit on the card's
// corner, so what overlays and marks add never changes a size.
import { useEffect, useState } from 'react';
import type { Graph } from '../ael/graph';
import { titleOf } from '../ael/title';
// From its module, not the `../atoms` barrel, which loads the search schemas (see `Canvas.tsx`).
import { kindLabel } from '../atoms/layer';
import type { Measure, TypeRole } from '../diagrams/measure';
import { useMeasure, warmMeasure } from '../diagrams/measure';
import type { AtlasGeometry, LayoutBox } from './elk';
import { HEADER, layoutAtlas, warmElk } from './elk';
import type { AtlasNode, Projection } from './projection';

/**
 * Starts what drawing the map waits for, its fonts and ELK, alongside the workspace's data rather
 * than after it: the System Map's route calls this as it begins to load.
 */
export function warmAtlas(): void {
  warmMeasure();
  warmElk();
}

const CARD = {
  padX: 10,
  padY: 5,
  /** Both sides' 1.5px border. */
  border: 3,
  icon: 14,
  gap: 6,
  /** A title or owner line. */
  line: 18,
  /** The facts line of a closed container. */
  facts: 16,
  /** A title wraps past this width, and its second line truncates there. */
  text: 136,
  /** An expand, collapse or drill button. */
  button: 28,
} as const;

/** Whether a projection mixes entity kinds (so cards name their kind above the title). */
function hasMixedKinds(nodes: readonly AtlasNode[]): boolean {
  let seen: string | undefined;
  const walk = (list: readonly AtlasNode[]): boolean => {
    for (const node of list) {
      if (seen === undefined) {
        seen = node.entity.kind;
      } else if (node.entity.kind !== seen) {
        return true;
      }
      if (walk(node.members)) {
        return true;
      }
    }
    return false;
  };
  return walk(nodes);
}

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
  /** Mixed-kind level (interior or Interfaces on): plain kind word above the title. */
  kind?: string;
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
  for (; i < tokens.length; i++) {
    const next = first + (tokens[i] as string);
    if (first !== '' && measure(next.trimEnd(), role) > max) {
      break;
    }
    first = next;
  }
  const rest = tokens.slice(i).join('');
  return rest === '' ? [first.trimEnd()] : [first.trimEnd(), rest];
}

/** A closed container's facts: how many components it holds, what it uses and forbids. */
export const partsText = (parts: number): string =>
  parts === 1 ? '1 component' : `${parts} components`;

/** A rolled count's badge: the relation glyph and the number. */
const BADGE = { glyph: 12, gap: 3, space: 10 } as const;

function factsWidth(node: AtlasNode, measure: Measure): number {
  if (node.parts === undefined) {
    return 0;
  }
  const badge = (count: number) =>
    count > 0 ? BADGE.space + BADGE.glyph + BADGE.gap + measure(String(count), 'mono') : 0;
  return (
    measure(partsText(node.parts), 'mono') +
    badge(node.rolled?.uses ?? 0) +
    badge(node.rolled?.forbids ?? 0)
  );
}

/**
 * Buttons on a card or header: expand or collapse a container, and on an open container's
 * header, drill into its interior (a card drills from the map card, or a double click).
 */
const buttonsOf = (node: AtlasNode): number => {
  if (node.open === true) {
    return 1 + (node.interior ? 1 : 0);
  }
  return node.parts !== undefined ? 1 : 0;
};

function cardOf(graph: Graph, node: AtlasNode, measure: Measure, mixed: boolean): Card {
  const title = nodeTitle(graph, node.key);
  const role: TypeRole = title.mono ? 'mono' : 'strong';
  const owner = node.owner === undefined ? undefined : nodeTitle(graph, node.owner).text;
  const kind = mixed && node.open !== true ? kindLabel(node.entity.kind) : undefined;
  return {
    // An open container's header has the room its members give it: one line.
    lines: node.open === true ? [title.text] : wrapTitle(title.text, role, measure, CARD.text),
    mono: title.mono,
    ...(owner === undefined ? {} : { owner }),
    ...(kind === undefined ? {} : { kind }),
  };
}

function box(
  graph: Graph,
  node: AtlasNode,
  measure: Measure,
  cards: Map<string, Card>,
  mixed: boolean,
): LayoutBox {
  const card = cardOf(graph, node, measure, mixed);
  cards.set(node.key, card);
  const role: TypeRole = card.mono ? 'mono' : 'strong';
  const kicker =
    card.kind !== undefined && card.owner !== undefined
      ? `${card.kind} / ${card.owner}`
      : (card.kind ?? card.owner);
  // Titles and owners wrap or truncate at the cap; the facts line never does.
  const text = Math.max(
    Math.min(
      CARD.text,
      Math.max(
        ...card.lines.map((l) => measure(l, role)),
        kicker === undefined ? 0 : measure(kicker, 'note'),
      ),
    ),
    factsWidth(node, measure),
  );
  const chrome = CARD.border + CARD.padX * 2 + CARD.icon + CARD.gap + buttonsOf(node) * CARD.button;
  if (node.open === true) {
    const title = measure(card.lines[0] ?? '', role);
    return {
      key: node.key,
      w: Math.ceil(chrome + title),
      h: HEADER,
      members: node.members.map((m) => box(graph, m, measure, cards, mixed)),
      side: node.stub,
    };
  }
  const lines = card.lines.length + (kicker === undefined ? 0 : 1);
  return {
    key: node.key,
    w: Math.ceil(chrome + text),
    h:
      CARD.border + CARD.padY * 2 + CARD.line * lines + (node.parts === undefined ? 0 : CARD.facts),
    members: [],
    side: node.stub,
  };
}

/** One projection drawn: its geometry and the cards the layout sized. */
export interface AtlasDrawing {
  projection: Projection;
  geometry: AtlasGeometry;
  cards: ReadonlyMap<string, Card>;
}

export async function atlasDrawing(
  projection: Projection,
  graph: Graph,
  measure: Measure,
): Promise<AtlasDrawing> {
  const cards = new Map<string, Card>();
  const mixed = hasMixedKinds(projection.nodes);
  const nodes = projection.nodes.map((n) => box(graph, n, measure, cards, mixed));
  const geometry = await layoutAtlas({
    nodes,
    // The resting skeleton is laid out; the rest is drawn only while an end is lit.
    links: projection.edges
      .filter((edge) => edge.route)
      .map((edge) => ({
        id: edge.id,
        src: edge.src,
        dst: edge.dst,
        ...(edge.upper === undefined ? {} : { upper: edge.upper }),
      })),
    frame: projection.level.kind === 'scope',
  });
  return { projection, geometry, cards };
}

/**
 * The drawing of `projection` once the fonts are measured and ELK has run. While a new
 * projection is laid out the last drawing stays (with its own projection), so a container
 * opening never blanks the canvas.
 */
export function useAtlasDrawing(projection: Projection, graph: Graph): AtlasDrawing | null {
  const measure = useMeasure();
  const [drawing, setDrawing] = useState<AtlasDrawing | null>(null);
  useEffect(() => {
    if (measure === null) {
      return;
    }
    let live = true;
    void atlasDrawing(projection, graph, measure).then((nextDrawing) => {
      if (live) {
        setDrawing(nextDrawing);
      }
    });
    return () => {
      live = false;
    };
  }, [projection, graph, measure]);
  return drawing;
}
