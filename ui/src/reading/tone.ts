// Typography tokens for the reading document, re-exporting shared layer tones from `atoms/tone`.
export { type LayerTone, TONE, tone } from '../atoms/tone';

/** Document item title: Geist Serif 16/22 with tight editorial tracking. */
export const ITEM_TITLE = 'font-serif text-[16px] leading-[22px] font-medium tracking-[-0.01em]';
/** Mono item titles (literal commands, config keys) at the same line height. */
export const ITEM_TITLE_MONO = 'font-mono text-[14px] leading-[22px] font-medium';
/** Chip text: Inter 12/16. */
export const CHIP_TEXT = 'text-[12px] leading-4';
