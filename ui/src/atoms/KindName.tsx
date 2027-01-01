import { clsx } from 'clsx';
import { isExternal } from '../ael/body';
import type { Entity } from '../ael/schema';
import { kindText, layerText } from './layer';

/** An entity's kind in words and in its facet's colour, as its title carries it. */
export function KindName({
  entity,
  className,
}: {
  entity: Pick<Entity, 'key' | 'body'>;
  className?: string;
}) {
  const { kind } = entity.key;
  return (
    <span data-kind-name={kind} className={clsx('t-label', layerText(kind), className)}>
      {kindText(kind, isExternal(entity.body))}
    </span>
  );
}
