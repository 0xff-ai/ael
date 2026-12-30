// The Document's spread: how wide its text and its margin set on a page of a given width.

/** The reading measure of 15px Inter Variable: a generous 640, never under 504 beside the margin. */
export const TEXT = { min: 504, max: 640 };
const MARGIN_W = { min: 280, max: 360 };
/** Between the text and the margin: the gutter the connector runs down. */
export const GAP = 32;
/** The least air left of the text (its hanging icons and hover band) and right of the margin. */
const AIR = { left: 36, right: 12 };
/** The margin shows once the page holds it beside the text: from a 1200 window, Explorer at rest. */
export const MARGIN_AT = AIR.left + TEXT.min + GAP + MARGIN_W.min + AIR.right;

/**
 * The spread for a page `width`: text and margin widths, and the air left of the text that sets
 * the whole spread (text, gutter, margin) centred. As the page narrows the air goes first, then
 * the margin, then the measure.
 */
export function spreadOf(
  width: number,
  margin: boolean,
): { text: number; margin: number; left: number } {
  if (width <= 0) {
    return { text: TEXT.max, margin: MARGIN_W.max, left: AIR.left };
  }
  const room = width - AIR.left - AIR.right;
  const centre = (spread: number) => Math.max(AIR.left, Math.floor((width - spread) / 2));
  if (!margin) {
    const text = Math.max(0, Math.min(TEXT.max, room - 12));
    return { text, margin: 0, left: centre(text) };
  }
  const side = Math.round(Math.min(MARGIN_W.max, Math.max(MARGIN_W.min, room - GAP - TEXT.max)));
  const text = Math.round(Math.min(TEXT.max, Math.max(TEXT.min, room - GAP - side)));
  return { text, margin: side, left: centre(text + GAP + side) };
}
