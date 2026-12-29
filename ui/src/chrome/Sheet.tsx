// The narrow layout's surfaces over the document: a bottom sheet (swipe down to dismiss), a left
// drawer (swipe left) and a full-screen page (a Dialog: it is dismissed by its own back control,
// Escape or browser back, never by a swipe). Each is modal, traps focus and closes on Escape.
import { Dialog } from '@base-ui/react/dialog';
import { Drawer } from '@base-ui/react/drawer';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';

type SheetKind = 'bottom' | 'left' | 'page';

interface SheetProps {
  kind: SheetKind;
  open: boolean;
  /** Any dismissal: swipe, backdrop, Escape. */
  onClose: () => void;
  /** Accessible name of the surface. */
  label: string;
  /** Fills the surface; scrolls itself. */
  children: ReactNode;
}

const FADE =
  'transition-[opacity] duration-150 ease-out data-starting-style:opacity-0 data-ending-style:opacity-0 data-swiping:duration-0 motion-reduce:transition-none';

const POPUP: Record<Exclude<SheetKind, 'page'>, string> = {
  bottom: clsx(
    'h-[85dvh] w-full pb-[env(safe-area-inset-bottom,0px)] [transform:translateY(var(--drawer-swipe-movement-y))]',
    FADE,
  ),
  left: clsx(
    'h-full w-[min(320px,85vw)] [transform:translateX(var(--drawer-swipe-movement-x))]',
    FADE,
  ),
};

export function Sheet({ kind, open, onClose, label, children }: SheetProps) {
  const onOpenChange = (next: boolean) => {
    if (!next) {
      onClose();
    }
  };
  if (kind === 'page') {
    return (
      <Dialog.Root open={open} onOpenChange={onOpenChange}>
        <Dialog.Portal>
          <Dialog.Popup
            aria-label={label}
            className={clsx('fixed inset-0 z-40 flex flex-col bg-panel outline-none', FADE)}
          >
            {children}
          </Dialog.Popup>
        </Dialog.Portal>
      </Dialog.Root>
    );
  }
  return (
    <Drawer.Root
      open={open}
      onOpenChange={onOpenChange}
      swipeDirection={kind === 'bottom' ? 'down' : 'left'}
    >
      <Drawer.Portal>
        <Drawer.Backdrop
          className={clsx(
            'fixed inset-0 z-40 min-h-dvh bg-bar opacity-[calc(0.3*(1-var(--drawer-swipe-progress,0)))] supports-[-webkit-touch-callout:none]:absolute',
            FADE,
          )}
        />
        <Drawer.Viewport
          className={clsx(
            'fixed inset-0 z-40 flex',
            kind === 'bottom' ? 'items-end' : 'items-stretch',
          )}
        >
          <Drawer.Popup
            aria-label={label}
            className={clsx('flex flex-col bg-panel outline-none', POPUP[kind])}
          >
            {kind === 'bottom' && (
              <span aria-hidden className="mx-auto mt-2 h-1 w-10 shrink-0 bg-tertiary" />
            )}
            <Drawer.Content className="flex min-h-0 flex-1 flex-col overscroll-contain">
              {children}
            </Drawer.Content>
          </Drawer.Popup>
        </Drawer.Viewport>
      </Drawer.Portal>
    </Drawer.Root>
  );
}
