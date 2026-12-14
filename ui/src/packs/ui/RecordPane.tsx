// The inspected record, docked where the `.ael` pane sits, or in a bottom sheet on a phone. One
// place for every perspective: the ledger, an entity's page, the document and the map.
import { XIcon } from '@phosphor-icons/react';
import { Sheet } from '../../chrome/Sheet';
import type { PackRow } from '../model';
import { RecordDetail } from './RecordDetail';

function Head({ onClose }: { onClose: () => void }) {
  return (
    <header className="flex h-9 shrink-0 items-center gap-2 border-resting border-b bg-panel px-2.5">
      <span className="t-caps text-secondary">Record</span>
      <button
        type="button"
        aria-label="Close record"
        onClick={onClose}
        className="touch-hit ml-auto flex size-7 items-center justify-center text-secondary hover:bg-selection hover:text-ink focus-inset"
      >
        <XIcon size={14} aria-hidden />
      </button>
    </header>
  );
}

export function RecordPane({ row, onClose }: { row: PackRow; onClose: () => void }) {
  return (
    <aside
      aria-label="Record"
      data-testid="record-pane"
      className="flex h-full min-w-0 flex-1 flex-col bg-ground"
    >
      <Head onClose={onClose} />
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4">
        <RecordDetail row={row} />
      </div>
    </aside>
  );
}

export function RecordSheet({ row, onClose }: { row: PackRow | undefined; onClose: () => void }) {
  return (
    <Sheet kind="bottom" label="Record" open={row !== undefined} onClose={onClose}>
      {row !== undefined && (
        <>
          <Head onClose={onClose} />
          <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4" data-testid="record-pane">
            <RecordDetail row={row} />
          </div>
        </>
      )}
    </Sheet>
  );
}
