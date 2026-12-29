// How a node is painted: its box, its facet's colour, and what the focus and the spotlight do to it.
import { clsx } from 'clsx';
import { match, P } from 'ts-pattern';
import type { EntityKind, Layer } from '../ael/keys';
import { layerOf } from '../ael/keys';
import type { Box } from '../diagrams/geometry';
import type { CanvasProps } from './Canvas';
import type { PlacedNode } from './elk';
import type { SpotClass } from './focus';
import { spotClass } from './focus';
import type { AtlasNode } from './projection';

/** What a node's link covers: an open container's header, else its card. */
export const clickBox = (placedNode: PlacedNode): Box => placedNode.label ?? placedNode.box;

export const place = (box: Box) => ({ left: box.x, top: box.y, width: box.w, height: box.h });

export const LAYER_BORDER: Record<Layer, string> = {
  intent: 'border-layer-intent',
  architecture: 'border-layer-architecture',
  behavior: 'border-layer-behavior',
  reasoning: 'border-layer-reasoning',
};

/**
 * An open container is drawn as a boundary on a technical drawing: one hairline frame in its
 * facet's colour, a recessed plate inside it, and its title and controls notched into the top edge,
 * so the chrome weighs less than the cards it holds. Nested plates alternate with ground by depth:
 * every level is one step from the level around it, however deep the nesting goes.
 */
export interface Surface {
  /** The container's body. */
  body: string;
  /** What lies around it: the canvas, or its parent's body. */
  outer: string;
}

const PLATE: Record<Layer, string> = {
  intent: '--ael-plate-intent',
  architecture: '--ael-plate-architecture',
  behavior: '--ael-plate-behavior',
  reasoning: '--ael-plate-reasoning',
};

/** Each open container's surfaces; containers come before their members. */
export function containerSurfaces(
  nodes: readonly PlacedNode[],
  atlas: ReadonlyMap<string, AtlasNode>,
): Map<string, Surface> {
  const out = new Map<string, Surface>();
  const depth = new Map<string, number>();
  for (const placedNode of nodes) {
    const nodeDepth = placedNode.parent === undefined ? 0 : (depth.get(placedNode.parent) ?? 0) + 1;
    depth.set(placedNode.key, nodeDepth);
    if (placedNode.label === undefined) {
      continue;
    }
    const outer =
      (placedNode.parent === undefined ? undefined : out.get(placedNode.parent)?.body) ??
      '--ael-ground';
    const body = nodeDepth % 2 === 0 ? PLATE[layerOfNode(atlas, placedNode.key)] : '--ael-ground';
    out.set(placedNode.key, { body, outer });
  }
  return out;
}

export const layerOfNode = (nodes: ReadonlyMap<string, AtlasNode>, key: string): Layer =>
  layerOf(nodes.get(key)?.entity.kind ?? 'component');

export const outOfSpot = (canvasProps: CanvasProps, key: string) =>
  canvasProps.spotlight !== undefined && spotClass(canvasProps.spotlight, key) === 'out';

/** Faded softly: outside the focus while something is focused, or outside the spotlight. */
export function dim(
  canvasProps: CanvasProps,
  key: string,
  highlighting: boolean,
  litKeys: ReadonlySet<string>,
): string {
  const outOfFocus = highlighting && !litKeys.has(key);
  return clsx((outOfFocus || outOfSpot(canvasProps, key)) && 'opacity-20');
}

/** An open container's frame keeps its members' context: it fades less. */
export function frameDim(canvasProps: CanvasProps, key: string, highlighting: boolean): string {
  const outOfFocus = highlighting && !canvasProps.highlight.keys.has(key);
  return clsx((outOfFocus || outOfSpot(canvasProps, key)) && 'opacity-35');
}

export const SPOT_FILL: Record<SpotClass, string> = {
  root: 'bg-invert text-on-invert',
  kept: 'bg-yellow text-bar',
  related: 'bg-ground text-secondary',
  out: 'bg-ground text-ink',
};

/** A card's icon tint per spotlight class; the classes not listed keep the default tint. */
export const ICON_TONE: Partial<Record<SpotClass, string>> = {
  root: 'text-on-invert',
  kept: 'text-bar',
};

/** A card's border class. A forbidden card, a stub, and a related card in a spotlight are dashed. */
export function cardBorder(
  kind: EntityKind,
  forbidden: boolean,
  stub: boolean | undefined,
  spot: SpotClass | undefined,
): string {
  return match({ forbidden, stub, spot })
    .with({ forbidden: true }, () => 'border-dashed border-forbid')
    .with({ stub: true }, () => 'border-dashed border-rail')
    .with({ spot: 'related' }, () => `border-dashed ${LAYER_BORDER[layerOf(kind)]}`)
    .otherwise(() => LAYER_BORDER[layerOf(kind)]);
}

/** A card's fill class: its spotlight class, else the forbidden, stub, or plain fill. */
export function cardFill(
  spot: SpotClass | undefined,
  forbidden: boolean,
  stub: boolean | undefined,
): string {
  return match({ spot, forbidden, stub })
    .with({ spot: P.string }, (card) => SPOT_FILL[card.spot])
    .with({ forbidden: true }, () => 'bg-forbid-tint text-ink')
    .with({ stub: true }, () => 'bg-ground text-secondary')
    .otherwise(() => 'bg-ground text-ink');
}

/** A card's `data-lit` state: absent while nothing is highlighted, else lit or faded. */
export function litState(highlighting: boolean, lit: boolean): 'lit' | 'faded' | undefined {
  if (!highlighting) {
    return undefined;
  }
  return lit ? 'lit' : 'faded';
}
