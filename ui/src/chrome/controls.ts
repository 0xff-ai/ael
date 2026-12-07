// Class strings for the small switches the subjects share, so a static name never reads as one
// of its segments and every pill is finger-sized on a touch screen.

/**
 * A one-of or several-of switch's segments, boxed together in a hairline frame (the Explorer's
 * group-by geometry), so the frame and not a caption says which words are clickable.
 */
export const SEGMENTS = 'inline-flex items-center gap-px border border-resting p-px';

/** A segment inside `SEGMENTS`: bare text until pressed. */
export const SEGMENT =
  't-label inline-flex h-[22px] items-center gap-1 px-1.5 text-secondary focus-inset hover:text-ink data-pressed:bg-invert data-pressed:text-on-invert pointer-coarse:h-9 pointer-coarse:px-2.5';

/** An on/off switch standing alone: outlined, so it reads as a control and not a segment. */
export const SWITCH =
  't-label inline-flex items-center border border-resting px-1.5 py-px data-pressed:bg-invert data-pressed:text-on-invert pointer-coarse:h-9 pointer-coarse:px-2.5';

/** A switch's static name: caps in the secondary ink, outside the segments' frame. */
export const SWITCH_NAME = 't-caps pr-1.5 text-secondary';
