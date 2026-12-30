// The shell's columns from 1024: the sidemap and the Explorer, the workspace, and the docked
// `.ael` pane. A sash between them drags their widths, which stay as the reader left them.
import { Allotment, LayoutPriority } from 'allotment';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { EXPLORER, SIDEMAP, SPEC_PANE } from './frame';

interface PaneSize {
  min: number;
  max: number;
  preferred: number;
}

const EXPLORER_KEY = 'ael.shell.explorer.width';
const SPEC_KEY = 'ael.shell.spec.width';

/** The width the reader last dragged a pane to, else its preferred one. */
const readWidth = (key: string, { min, max, preferred }: PaneSize): number => {
  try {
    const kept = Number(localStorage.getItem(key));
    return kept >= min && kept <= max ? kept : preferred;
  } catch {
    return preferred;
  }
};
const keepWidth = (key: string, { min }: PaneSize, width: number) => {
  if (width >= min) {
    try {
      localStorage.setItem(key, String(Math.round(width)));
    } catch {}
  }
};

export function Panes({
  sidemap,
  explorer,
  spec,
  children,
}: {
  sidemap: ReactNode;
  explorer: ReactNode;
  /** The docked `.ael` pane, or `false` while it is closed. */
  spec: ReactNode;
  children: ReactNode;
}) {
  const [explorerWidth] = useState(() => readWidth(EXPLORER_KEY, EXPLORER));
  const [specWidth] = useState(() => readWidth(SPEC_KEY, SPEC_PANE));
  return (
    <Allotment
      proportionalLayout={false}
      onDragEnd={(sizes) => {
        keepWidth(EXPLORER_KEY, EXPLORER, (sizes[0] ?? 0) - SIDEMAP);
        if (spec !== false) {
          keepWidth(SPEC_KEY, SPEC_PANE, sizes[2] ?? 0);
        }
      }}
    >
      <Allotment.Pane
        minSize={SIDEMAP + EXPLORER.min}
        maxSize={SIDEMAP + EXPLORER.max}
        preferredSize={SIDEMAP + explorerWidth}
      >
        <div className="flex h-full bg-panel">
          <div className="flex h-full shrink-0 flex-col" style={{ width: SIDEMAP }}>
            {sidemap}
          </div>
          <nav
            aria-label="Explorer"
            className="h-full min-w-0 flex-1 overflow-hidden border-resting border-l"
          >
            {explorer}
          </nav>
        </div>
      </Allotment.Pane>
      <Allotment.Pane priority={LayoutPriority.High} minSize={320}>
        <div className="flex h-full">{children}</div>
      </Allotment.Pane>
      {spec !== false && (
        <Allotment.Pane minSize={SPEC_PANE.min} maxSize={SPEC_PANE.max} preferredSize={specWidth}>
          <div className="flex h-full border-resting border-l">{spec}</div>
        </Allotment.Pane>
      )}
    </Allotment>
  );
}
