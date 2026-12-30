// The picking rule of the gliding hover highlight (Glide), kept pure so it is tested without layout.

type GlideAxis = 'x' | 'y' | 'xy';

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/**
 * The item a pointer at `point` lights: the one it is inside, else the one whose centre is nearest
 * along `axis` (`y` for lists, `x` for strips, `xy` for grids). Ties keep the first. -1 when
 * `boxes` is empty. Boxes and point share one coordinate space.
 */
export function nearestItem(
  boxes: readonly Box[],
  point: { x: number; y: number },
  axis: GlideAxis,
): number {
  const inside = boxes.findIndex(
    (box) =>
      point.x >= box.left &&
      point.x < box.left + box.width &&
      point.y >= box.top &&
      point.y < box.top + box.height,
  );
  if (inside !== -1) {
    return inside;
  }
  let best = -1;
  let bestDistance = Number.POSITIVE_INFINITY;
  boxes.forEach((box, i) => {
    const dx = axis === 'y' ? 0 : point.x - (box.left + box.width / 2);
    const dy = axis === 'x' ? 0 : point.y - (box.top + box.height / 2);
    const distance = dx * dx + dy * dy;
    if (distance < bestDistance) {
      best = i;
      bestDistance = distance;
    }
  });
  return best;
}
