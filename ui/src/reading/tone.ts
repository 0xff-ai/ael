// Literal per-layer class names for the reading options (Tailwind only sees whole strings), and
// the type the reading document uses beyond the shared roles.
import type { Layer } from '../ael/keys';

interface LayerTone {
  text: string;
  bg: string;
  tint: string;
  border: string;
  decoration: string;
  /** The layer colour that reads on the invert fill. */
  textInv: string;
  /** Pointer hover as a tint fill. */
  hoverTint: string;
  /** Pointer hover as a border in the layer colour. */
  hoverBorder: string;
  /** Hover on the enclosing `group` as an underline in the layer colour. */
  groupHoverDecoration: string;
}

export const TONE: Record<Layer, LayerTone> = {
  intent: {
    text: 'text-layer-intent',
    bg: 'bg-layer-intent',
    tint: 'bg-tint-intent',
    border: 'border-layer-intent',
    decoration: 'decoration-layer-intent',
    textInv: 'text-layer-intent-inv',
    hoverTint: 'hover:bg-tint-intent',
    hoverBorder: 'hover:border-layer-intent',
    groupHoverDecoration: 'group-hover:decoration-layer-intent',
  },
  architecture: {
    text: 'text-layer-architecture',
    bg: 'bg-layer-architecture',
    tint: 'bg-tint-architecture',
    border: 'border-layer-architecture',
    decoration: 'decoration-layer-architecture',
    textInv: 'text-layer-architecture-inv',
    hoverTint: 'hover:bg-tint-architecture',
    hoverBorder: 'hover:border-layer-architecture',
    groupHoverDecoration: 'group-hover:decoration-layer-architecture',
  },
  behavior: {
    text: 'text-layer-behavior',
    bg: 'bg-layer-behavior',
    tint: 'bg-tint-behavior',
    border: 'border-layer-behavior',
    decoration: 'decoration-layer-behavior',
    textInv: 'text-layer-behavior-inv',
    hoverTint: 'hover:bg-tint-behavior',
    hoverBorder: 'hover:border-layer-behavior',
    groupHoverDecoration: 'group-hover:decoration-layer-behavior',
  },
  reasoning: {
    text: 'text-layer-reasoning',
    bg: 'bg-layer-reasoning',
    tint: 'bg-tint-reasoning',
    border: 'border-layer-reasoning',
    decoration: 'decoration-layer-reasoning',
    textInv: 'text-layer-reasoning-inv',
    hoverTint: 'hover:bg-tint-reasoning',
    hoverBorder: 'hover:border-layer-reasoning',
    groupHoverDecoration: 'group-hover:decoration-layer-reasoning',
  },
};

/** Neutral stand-in for chips that belong to no layer (the fold chip). */
const NEUTRAL: LayerTone = {
  text: 'text-secondary',
  bg: 'bg-secondary',
  tint: 'bg-panel',
  border: 'border-tertiary',
  decoration: 'decoration-tertiary',
  textInv: 'text-on-invert',
  hoverTint: 'hover:bg-panel',
  hoverBorder: 'hover:border-tertiary',
  groupHoverDecoration: 'group-hover:decoration-tertiary',
};

export const tone = (layer: Layer | undefined): LayerTone =>
  layer === undefined ? NEUTRAL : TONE[layer];

/** Document item title: Geist Serif 16/22 with tight editorial tracking. */
export const ITEM_TITLE = 'font-serif text-[16px] leading-[22px] font-medium tracking-[-0.01em]';
/** Mono item titles (literal commands, config keys) at the same line height. */
export const ITEM_TITLE_MONO = 'font-mono text-[14px] leading-[22px] font-medium';
/** Chip text: Inter 12/16. */
export const CHIP_TEXT = 'text-[12px] leading-4';
