import type { ReactNode } from 'react';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { EntityStub } from '../document';

/**
 * An entity stub in a document list. The stub's reference is the link to its page;
 * `data-entity-key` lets the workbench tell which entities are on screen. `children` sit in a
 * column of their own beside the stub, aligned down the list; below 640 they go under it.
 */
export function StubRow({
  detail,
  showKind = false,
  children,
}: {
  detail: ShowEntityDetail;
  showKind?: boolean;
  children?: ReactNode;
}) {
  return (
    <div
      data-entity-key={keyOf(detail.entity.key)}
      className={
        children
          ? 'grid gap-x-4 py-1 sm:grid-cols-[minmax(0,1fr)_minmax(0,15rem)] sm:items-center'
          : 'flex items-center gap-3 py-0.5'
      }
    >
      <span className="block min-w-0">
        <EntityStub detail={detail} showKind={showKind} />
      </span>
      {children}
    </div>
  );
}
