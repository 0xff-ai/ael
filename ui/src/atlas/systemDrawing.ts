// The system level's drawing: what each card says, its size, and the layout that reads best in the
// room there is (`systemLayout.ts`). Every card says what it does where the whole map then still
// stands near 100%; otherwise every card shows its name alone, so cards that look alike say as much.
// An interface is a box of its own, above what implements it.
import { isExternal } from '../ael/body';
import type { Graph } from '../ael/graph';
import type { Box, Point } from '../diagrams/geometry';
import type { Measure, TypeRole } from '../diagrams/measure';
import type { AtlasGeometry, LayoutBox, LayoutLink } from './elk';
import type { AtlasDrawing, Card } from './geometry';
import { controlsOf, factsOf, factsWidth, nodeTitle } from './geometry';
import type { AtlasEdge, AtlasNode, Projection } from './projection';
import type { SystemLayout } from './systemLayout';
import { bestLayout, fittingZoom, systemLayouts } from './systemLayout';

/** A card, in CSS px. */
const TILE = {
  padX: 14,
  padY: 10,
  border: 1,
  icon: 14,
  /** From the kind's icon to the title. */
  iconGap: 6,
  /** The title, `t-strong`. */
  title: 20,
  /** A closed container's facts, `t-note`, and the gap above them. */
  facts: 15,
  factsGap: 4,
  /** A statement line, `t-label`, and the gap above the first. */
  line: 18,
  under: 4,
  /** An interface's box, while cards show names alone. */
  interface: 32,
  /** A card with its statement is at least this wide. */
  column: 250,
  /** An open container's title, across its frame's top edge. */
  head: 24,
  /** From the frame's corner to the title's notch or its controls, and inside the notch. */
  notch: 8,
  notchPadX: 6,
} as const;

/** The least zoom at which a map shows every card's statement. */
const STATEMENTS_K = 0.92;

/** Siblings that end in the same words drop them: "Go language pack" beside its like is "Go". */
const SHARED = { siblings: 4, chars: 6 } as const;

function shortTitles(graph: Graph, siblings: readonly AtlasNode[]): ReadonlyMap<string, string> {
  const titles = new Map(siblings.map((node) => [node.key, nodeTitle(graph, node.key).text]));
  const tails = new Map<string, string[]>();
  for (const [key, title] of titles) {
    const words = title.split(' ');
    for (let i = 1; i < words.length; i++) {
      const tail = words.slice(i).join(' ');
      tails.set(tail, [...(tails.get(tail) ?? []), key]);
    }
  }
  const [shared] = [...tails]
    .filter(([tail, keys]) => keys.length >= SHARED.siblings && tail.length > SHARED.chars)
    .sort((a, b) => b[1].length * b[0].length - a[1].length * a[0].length);
  if (shared !== undefined) {
    const [tail, keys] = shared;
    for (const key of keys) {
      titles.set(key, (titles.get(key) ?? key).slice(0, -tail.length - 1));
    }
  }
  return titles;
}

/** How many lines `text` takes in `width`, broken at spaces. */
function lineCount(text: string, measure: Measure, width: number): number {
  const space = measure('a a', 'label') - measure('aa', 'label');
  let lines = 1;
  let x = 0;
  for (const word of text.split(' ')) {
    const w = measure(word, 'label');
    if (x > 0 && x + space + w > width) {
      lines++;
      x = 0;
    }
    x += (x > 0 ? space : 0) + w;
  }
  return lines;
}

const TEXT_TOP = TILE.border + TILE.padY;

/** What a closed card holds: its name, a closed container's facts, and its statement. */
class TileContent {
  readonly card: Card;
  private readonly node: AtlasNode;
  private readonly measure: Measure;
  private readonly statement: string;
  /** What the borders, the padding and the button take from the card's width. */
  private readonly chrome: number;
  /** The title's width, or the facts' where they run longer. */
  private readonly text: number;

  constructor(
    node: AtlasNode,
    name: string,
    { graph, measure }: { graph: Graph; measure: Measure },
  ) {
    const { text, mono } = nodeTitle(graph, node.key);
    const entity = graph.get(node.key)?.entity;
    const external = entity?.body !== undefined && isExternal(entity.body);
    this.node = node;
    this.measure = measure;
    this.statement = entity?.statement ?? '';
    this.card = { lines: [name], mono, tile: { title: text, external } };
    this.chrome = (TILE.border + TILE.padX) * 2 + controlsOf(node);
    const role: TypeRole = mono ? 'mono' : 'strong';
    this.text = Math.max(TILE.icon + TILE.iconGap + measure(name, role), factsWidth(node, measure));
  }

  get saying(): Card {
    const { statement, card } = this;
    return statement === '' || card.tile === undefined
      ? card
      : { ...card, tile: { ...card.tile, statement } };
  }

  width(statements: boolean): number {
    return Math.max(Math.ceil(this.text + this.chrome), statements ? TILE.column : 0);
  }

  /** The height that shows everything the card says at width `w`. */
  height(w: number, statements: boolean): number {
    const speaks = statements && this.statement !== '';
    if (this.node.entity.kind === 'interface' && !speaks) {
      return TILE.interface;
    }
    const lines = speaks ? lineCount(this.statement, this.measure, w - this.chrome) : 0;
    return TEXT_TOP * 2 + this.headHeight() + (speaks ? TILE.under + lines * TILE.line : 0);
  }

  /** The title, and the facts below it. */
  private headHeight(): number {
    return TILE.title + (this.node.parts === undefined ? 0 : TILE.factsGap + TILE.facts);
  }

  /** Where a line that names a part of the card in `box` ends. */
  parts({ x, y, w, h }: Box): Map<BoxPart, Point> {
    const out = new Map<BoxPart, Point>();
    const left = x + TOUCH;
    const title = y + TEXT_TOP;
    const text = x + TILE.border + TILE.padX + TILE.icon + TILE.iconGap;
    out.set('kind', { x: left, y: title + TILE.title / 2 });
    out.set('name', {
      x: text + this.measure(this.card.lines[0] ?? '', this.card.mono ? 'mono' : 'strong') / 2,
      y: title,
    });
    if (factsOf(this.node).length > 0) {
      out.set('inside', { x: left, y: title + TILE.title + TILE.factsGap + TILE.facts / 2 });
    }
    if (this.statement !== '') {
      out.set('statement', { x: left, y: title + this.headHeight() + TILE.under + TILE.line / 2 });
    }
    const controls = controlsOf(this.node);
    if (controls > 0) {
      out.set('open', { x: x + w - TILE.border - controls / 2, y: y + h / 2 + 10 });
    }
    return out;
  }
}

/** Every card of a system, and the boxes to lay out. */
class SystemTiles {
  readonly tiles = new Map<string, TileContent>();
  private readonly titles = new Map<string, { card: Card; w: number }>();
  private readonly roots: readonly AtlasNode[];

  constructor(projection: Projection, graph: Graph, measure: Measure) {
    this.roots = projection.nodes;
    const add = (siblings: readonly AtlasNode[]) => {
      const names = shortTitles(graph, siblings);
      for (const node of siblings) {
        const tile = new TileContent(node, names.get(node.key) ?? node.key, { graph, measure });
        if (node.open === true) {
          // From the frame's corner to the notch, the title in it, and its controls.
          const [name = ''] = tile.card.lines;
          const title = measure(name, tile.card.mono ? 'mono' : 'strong');
          const notch = TILE.notchPadX * 2 + TILE.icon + TILE.iconGap + title;
          const w = Math.ceil(TILE.notch * 2 + notch + controlsOf(node));
          this.titles.set(node.key, { card: tile.card, w });
          add(node.members);
        } else {
          this.tiles.set(node.key, tile);
        }
      }
    };
    add(projection.nodes);
  }

  cards(statements: boolean): Map<string, Card> {
    return new Map([
      ...Array.from(this.titles, ([key, { card }]) => [key, card] as const),
      ...Array.from(
        this.tiles,
        ([key, tile]) => [key, statements ? tile.saying : tile.card] as const,
      ),
    ]);
  }

  boxes(statements: boolean): LayoutBox[] {
    const boxOf = (node: AtlasNode): LayoutBox => {
      const { key } = node;
      const title = this.titles.get(key);
      if (title !== undefined) {
        return { key, w: title.w, h: TILE.head, members: node.members.map(boxOf) };
      }
      const tile = this.tiles.get(key);
      const w = tile?.width(statements) ?? 0;
      return { key, w, h: tile?.height(w, statements) ?? 0, members: [] };
    };
    return this.roots.map(boxOf);
  }
}

/** The area of the closed boxes: the least a map of them takes. */
const areaOf = (boxes: readonly LayoutBox[]): number =>
  boxes.reduce(
    (area, { w, h, members }) => area + (members.length === 0 ? w * h : areaOf(members)),
    0,
  );

/** The lines drawn at rest, each from the box that stands above to the one below. */
interface RestingLines {
  links: LayoutLink[];
  /** The link each edge is drawn along, and whether it runs against it. */
  along: ReadonlyMap<string, { link: string; against: boolean }>;
}

/** One line for each two boxes, whichever of them uses the other, or both. */
function restingLines(edges: readonly AtlasEdge[]): RestingLines {
  const links = new Map<string, LayoutLink>();
  const along = new Map<string, { link: string; against: boolean }>();
  for (const { id, src, dst, upper } of edges.filter((edge) => edge.route)) {
    const [from, to] = upper === dst ? [dst, src] : [src, dst];
    const back = links.get(`${to}\n${from}`);
    const link = back ?? links.get(`${from}\n${to}`) ?? { id, src: from, dst: to };
    links.set(`${link.src}\n${link.dst}`, link);
    along.set(id, { link: link.id, against: link.src !== src });
  }
  return { links: [...links.values()], along };
}

/** The drawings of one system: laid out once, and chosen from for each area it is shown in. */
export class SystemDrawings {
  private readonly projection: Projection;
  private readonly tiles: SystemTiles;
  private readonly lines: RestingLines;
  private readonly tried = new Map<boolean, Promise<SystemLayout[]>>();

  constructor(projection: Projection, graph: Graph, measure: Measure) {
    this.projection = projection;
    this.tiles = new SystemTiles(projection, graph, measure);
    this.lines = restingLines(projection.edges);
  }

  /** The drawing that reads best in `area`. */
  async drawingFor(area: { w: number; h: number }): Promise<AtlasDrawing> {
    // Boxes that fill the area on their own leave no room for the lines: nothing to try.
    const room = (area.w * area.h) / STATEMENTS_K ** 2;
    if (areaOf(this.tiles.boxes(true)) < room) {
      const saying = bestLayout(await this.layouts(true), area);
      if (saying !== undefined && fittingZoom(saying, area) >= STATEMENTS_K) {
        return this.drawn(saying, true);
      }
    }
    const named = bestLayout(await this.layouts(false), area);
    return this.drawn(named ?? { width: 0, height: 0, nodes: [], lines: new Map() }, false);
  }

  private layouts(statements: boolean): Promise<SystemLayout[]> {
    const layouts =
      this.tried.get(statements) ?? systemLayouts(this.tiles.boxes(statements), this.lines.links);
    this.tried.set(statements, layouts);
    return layouts;
  }

  private drawn(
    { width, height, nodes, lines }: Omit<SystemLayout, 'cost'>,
    statements: boolean,
  ): AtlasDrawing {
    const edges = Array.from(this.lines.along).flatMap(([id, { link, against }]) => {
      const points = lines.get(link);
      return points === undefined ? [] : [{ id, points: against ? points.toReversed() : points }];
    });
    const geometry: AtlasGeometry = { width, height, nodes, edges };
    return { projection: this.projection, geometry, cards: this.tiles.cards(statements) };
  }
}

/** What a box shows, and what a closed container's button does. */
export type BoxPart = 'kind' | 'name' | 'inside' | 'statement' | 'open';

/** A part's line ends this far inside the box's edge, clear of its text. */
const TOUCH = 5;

/** A closed box on its own, saying all a box can say, and where each part of it is. */
export interface BoxAnatomy {
  drawing: AtlasDrawing;
  parts: ReadonlyMap<BoxPart, Point>;
}

/** The closed box of the system that shows the most parts at width `w`. */
export function boxAnatomy(
  projection: Projection,
  graph: Graph,
  measure: Measure,
  w: number,
): BoxAnatomy | undefined {
  const { tiles } = new SystemTiles(projection, graph, measure);
  const anatomies = Array.from(tiles, ([key, tile]): BoxAnatomy => {
    const box = { x: 0, y: 0, w, h: tile.height(w, true) };
    const geometry = { width: w, height: box.h, nodes: [{ key, box, side: false }], edges: [] };
    return {
      drawing: { projection, geometry, cards: new Map([[key, tile.saying]]) },
      parts: tile.parts(box),
    };
  });
  return anatomies.reduce<BoxAnatomy | undefined>(
    (best, anatomy) =>
      best === undefined || anatomy.parts.size > best.parts.size ? anatomy : best,
    undefined,
  );
}
