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
import { type Measure, type TypeRole, useMeasure, warmMeasure } from '../diagrams/measure';
import { type AtlasGeometry, HEADER, type LayoutBox, layoutAtlas, warmElk } from './elk';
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
export function hasMixedKinds(nodes: readonly AtlasNode[]): boolean {
  let seen: string | undefined;
  const walk = (list: readonly AtlasNode[]): boolean => {
    for (const n of list) {
      if (seen === undefined) seen = n.entity.kind;
      else if (n.entity.kind !== seen) return true;
      if (walk(n.members)) return true;
    }
    return false;
  };
  return walk(nodes);
}

/** A node's title as drawn: the entity's title, or its key when it is not in the graph. */
export function nodeTitle(graph: Graph, key: string): { text: string; mono: boolean } {
  const d = graph.get(key);
  return d === undefined ? { text: key, mono: true } : titleOf(d.entity);
}

/** What a card shows, laid out: its title's lines, optional owner, and kind label on mixed maps. */
export interface Card {
  lines: string[];
  mono: boolean;
  /** Scoped level: the child component owning the node, above its title. */
  owner?: string;
  /** Mixed-kind level (interior or Interfaces on): plain kind word above the title. */
  kind?: string;
  /** Member rows under the title: owned entities a shown pack's records name (their keys). */
  members?: readonly string[];
}

/** A card's member rows: one 16px mono line each, at most this many. */
export const MEMBER = { row: 16, max: 4, gap: 4 } as const;

/**
 * `text` broken into at most two lines no wider than `max`, at spaces and at code segment
 * boundaries (`_`, `/`, `.`, `:`, `-`). The second line takes the rest (it truncates).
 */
function wrapTitle(text: string, role: TypeRole, measure: Measure, max: number): string[] {
  if (measure(text, role) <= max) return [text];
  const tokens = text.split(/(?<=[\s_/.:-])/);
  let first = '';
  let i = 0;
  for (; i < tokens.length; i++) {
    const next = first + (tokens[i] as string);
    if (first !== '' && measure(next.trimEnd(), role) > max) break;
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
  if (node.parts === undefined) return 0;
  const badge = (n: number) =>
    n > 0 ? BADGE.space + BADGE.glyph + BADGE.gap + measure(String(n), 'mono') : 0;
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
const buttonsOf = (node: AtlasNode): number =>
  node.open === true ? 1 + (node.interior ? 1 : 0) : node.parts !== undefined ? 1 : 0;

function cardOf(
  graph: Graph,
  node: AtlasNode,
  measure: Measure,
  mixed: boolean,
  members: readonly string[] | undefined,
): Card {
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
    ...(members === undefined || members.length === 0 || node.open === true
      ? {}
      : { members: members.slice(0, MEMBER.max) }),
  };
}

/** A member row's label: the owned entity's own name, after its component. */
export const memberLabel = (key: string): string => {
  const id = key.slice(key.indexOf('.') + 1);
  return id.slice(id.lastIndexOf(':') + 1);
};

function box(
  graph: Graph,
  node: AtlasNode,
  measure: Measure,
  cards: Map<string, Card>,
  mixed: boolean,
  members: ReadonlyMap<string, readonly string[]>,
): LayoutBox {
  const card = cardOf(graph, node, measure, mixed, members.get(node.key));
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
      members: node.members.map((m) => box(graph, m, measure, cards, mixed, members)),
      side: node.stub,
    };
  }
  const lines = card.lines.length + (kicker === undefined ? 0 : 1);
  const rows = card.members ?? [];
  // Member rows: a glyph slot, then the name, never wider than a title.
  const memberW = Math.max(
    0,
    ...rows.map((m) => Math.min(CARD.text, 14 + measure(memberLabel(m), 'mono-s'))),
  );
  return {
    key: node.key,
    w: Math.ceil(chrome + Math.max(text, memberW)),
    h:
      CARD.border +
      CARD.padY * 2 +
      CARD.line * lines +
      (node.parts === undefined ? 0 : CARD.facts) +
      (rows.length === 0 ? 0 : MEMBER.gap + MEMBER.row * rows.length),
    members: [],
    side: node.stub,
  };
}

const NO_MEMBERS: ReadonlyMap<string, readonly string[]> = new Map();

/** One projection drawn: its geometry and the cards the layout sized. */
export interface AtlasDrawing {
  projection: Projection;
  geometry: AtlasGeometry;
  cards: ReadonlyMap<string, Card>;
}

export async function atlasDrawing(
  p: Projection,
  graph: Graph,
  measure: Measure,
  members: ReadonlyMap<string, readonly string[]> = NO_MEMBERS,
): Promise<AtlasDrawing> {
  const cards = new Map<string, Card>();
  const mixed = hasMixedKinds(p.nodes);
  const nodes = p.nodes.map((n) => box(graph, n, measure, cards, mixed, members));
  const geometry = await layoutAtlas({
    nodes,
    // The resting skeleton is laid out; the rest is drawn only while an end is lit.
    links: p.edges
      .filter((e) => e.route)
      .map((e) => ({
        id: e.id,
        src: e.src,
        dst: e.dst,
        ...(e.upper === undefined ? {} : { upper: e.upper }),
      })),
    frame: p.level.kind === 'scope',
  });
  return { projection: p, geometry, cards };
}

/**
 * The drawing of `projection` once the fonts are measured and ELK has run. While a new
 * projection is laid out the last drawing stays (with its own projection), so a container
 * opening never blanks the canvas.
 */
export function useAtlasDrawing(
  projection: Projection,
  graph: Graph,
  members: ReadonlyMap<string, readonly string[]> = NO_MEMBERS,
): AtlasDrawing | null {
  const measure = useMeasure();
  const [drawing, setDrawing] = useState<AtlasDrawing | null>(null);
  useEffect(() => {
    if (measure === null) return;
    let live = true;
    void atlasDrawing(projection, graph, measure, members).then((d) => {
      if (live) setDrawing(d);
    });
    return () => {
      live = false;
    };
  }, [projection, graph, measure, members]);
  return drawing;
}
