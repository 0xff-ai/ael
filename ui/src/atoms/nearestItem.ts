// The picking rule of the gliding hover highlight (Glide), kept pure so it is tested without layout.

type GlideAxis = 'x' | 'y' | 'xy';

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/**
 * The item a pointer at `p` lights: the one it is inside, else the one whose centre is nearest
 * along `axis` (`y` for lists, `x` for strips, `xy` for grids). Ties keep the first. -1 when
 * `boxes` is empty. Boxes and point share one coordinate space.
 */
export function nearestItem(
  boxes: readonly Box[],
  p: { x: number; y: number },
  axis: GlideAxis,
): number {
  const inside = boxes.findIndex(
    (b) => p.x >= b.left && p.x < b.left + b.width && p.y >= b.top && p.y < b.top + b.height,
  );
  if (inside !== -1) {
    return inside;
  }
  let best = -1;
  let bestDistance = Number.POSITIVE_INFINITY;
  boxes.forEach((b, i) => {
    const dx = axis === 'y' ? 0 : p.x - (b.left + b.width / 2);
    const dy = axis === 'x' ? 0 : p.y - (b.top + b.height / 2);
    const distance = dx * dx + dy * dy;
    if (distance < bestDistance) {
      best = i;
      bestDistance = distance;
    }
  });
  return best;
}
