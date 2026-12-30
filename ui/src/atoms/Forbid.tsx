// The forbids mark: a prohibit sign in the forbid red, the palette's only red. It marks a
// boundary a component must not cross, wherever one is drawn: margin, relation lists, the
// boundary chart, the matrix and the graph's key.
import { ProhibitIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';

/** Relations drawn in the forbid red: the boundary itself, not the decision it cites (`forbids_per`). */
export const isForbidRel = (rel: string): boolean => rel === 'forbids';

/** Decorative: the relation is always named beside it. */
export function ForbidIcon({
  size = 14,
  className = '',
}: {
  size?: 12 | 14 | 16;
  className?: string;
}) {
  return (
    <ProhibitIcon
      size={size}
      weight="bold"
      aria-hidden
      data-forbid
      className={clsx('shrink-0 text-forbid', className)}
    />
  );
}
