// The shell's keyboard: one `keydown` listener on the window. Keys typed into a field belong to
// the field, so events from inputs, selects, textareas and editable content are ignored, as are
// events a component already handled (`defaultPrevented`).
//
//   ⌘K            Jump
//   [ / ]         previous / next entity in the Explorer's order: on a page, its page; in the
//                 document or on the System Map, the reader's place there
//   ⌘B / Ctrl+B   open or close the Explorer's drawer (one column; wider, it is always there)
//   g o           the system
import { useNavigate } from '@tanstack/react-router';
import { useEffect } from 'react';
import { carried, shellSearch } from '../ael/search';

/** Time allowed between `g` and the key that completes the chord. */
const CHORD_MS = 1000;

export function useShellKeys({
  ws,
  sequence,
  current,
  along,
  onPlace,
  openJump,
  toggleExplorer,
  toggleSpec,
}: {
  ws: string;
  /** Entity keys in the Explorer's order. */
  sequence: readonly string[];
  /** The entity the reader is at. */
  current: string | undefined;
  /** What the brackets walk: entity pages, or the place in the document or on the map. */
  along: 'page' | 'place' | undefined;
  /** Moves the reader's place to an entity. */
  onPlace: (key: string) => void;
  openJump: () => void;
  /** One column: the Explorer's drawer. */
  toggleExplorer?: () => void;
  /** Toggle the docked `.ael` spec pane (`\`). */
  toggleSpec?: () => void;
}) {
  const navigate = useNavigate();
  useEffect(() => {
    let chordAt = Number.NEGATIVE_INFINITY;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || fromField(e.target)) {
        return;
      }
      if ((e.metaKey || e.ctrlKey) && !e.altKey && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        openJump();
        return;
      }
      if (
        toggleExplorer !== undefined &&
        (e.metaKey || e.ctrlKey) &&
        !e.altKey &&
        !e.shiftKey &&
        e.key.toLowerCase() === 'b'
      ) {
        e.preventDefault();
        toggleExplorer();
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) {
        return;
      }
      if (e.key === '\\' && toggleSpec !== undefined) {
        e.preventDefault();
        toggleSpec();
        return;
      }
      if ((e.key === '[' || e.key === ']') && along !== undefined) {
        const at = current === undefined ? -1 : sequence.indexOf(current);
        const next =
          e.key === ']' ? sequence[at + 1] : at === -1 ? sequence.at(-1) : sequence[at - 1];
        if (next === undefined) {
          return;
        }
        if (along === 'place') {
          onPlace(next);
          return;
        }
        void navigate({
          to: '/w/$ws/e/$key',
          params: { ws, key: next },
          search: (prev) => carried(shellSearch.parse(prev)),
        });
      } else if (e.key === 'g') {
        chordAt = e.timeStamp;
        return;
      } else if (e.key === 'o' && e.timeStamp - chordAt < CHORD_MS) {
        void navigate({
          to: '/w/$ws',
          params: { ws },
          search: (prev) => ({ ...carried(shellSearch.parse(prev)), view: 'overview' as const }),
        });
      }
      chordAt = Number.NEGATIVE_INFINITY;
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [ws, sequence, current, along, onPlace, openJump, toggleExplorer, toggleSpec, navigate]);
}

function fromField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  return (
    target.isContentEditable ||
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement
  );
}
