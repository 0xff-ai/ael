import { clsx } from 'clsx';
import type { ShowEntityDetail } from '../ael/schema';
import { kindLabel, layerText, Ref } from '../atoms';

/**
 * One 22px row standing for an entity in a list. Homogeneous lists (whose heading already names
 * the kind) omit the kind label; mixed lists pass `showKind` to show a quiet left-aligned kind
 * word in the facet's colour instead of dumping the raw machine key.
 */
export function EntityStub({
  detail,
  showKind = false,
}: {
  detail: ShowEntityDetail;
  showKind?: boolean;
}) {
  const { key } = detail.entity;
  return (
    <div className="flex min-h-[22px] min-w-0 items-center gap-2.5 overflow-hidden whitespace-nowrap">
      {showKind && (
        <span className={clsx('t-note w-[84px] shrink-0', layerText(key.kind))}>
          {kindLabel(key.kind)}
        </span>
      )}
      <Ref entityKey={key} fit />
    </div>
  );
}
