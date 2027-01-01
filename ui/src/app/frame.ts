// How the shell spends the viewport. Under the top bar and the perspectives, from 1024: the
// sidemap's column and the Explorer, always there and level with the workspace, the Explorer's
// edge a sash that drags its width between 220 and 420. Right of them, the workspace: one view at
// a time, whole (the System Map full-bleed, the document, a page). Below 1024 the
// Explorer is a drawer. The workspace scrolls on its own, never the window.

export const SIDEMAP = 56;
/** The Explorer: the width it opens at, and how far its edge drags. */
export const EXPLORER = { min: 220, preferred: 280, max: 420 } as const;
/** The docked pane, the selected entity or its source: how far its edge drags. */
export const SPEC_PANE = { min: 320, max: 1100 } as const;
/** The document's column with its gutters: what the pane leaves the text, where there is room. */
const TEXT_COLUMN = 660;
/**
 * The width the docked pane opens at: what the text's full column leaves, between 360 and 520. From
 * 1356 up, opening the pane moves no line of the document.
 */
export const paneWidth = (viewport: number): number =>
  Math.min(520, Math.max(360, viewport - SIDEMAP - EXPLORER.preferred - TEXT_COLUMN));
export const MAIN_WIDTH = 704;
/** The bar over the Document's text, its hairline included; taller under a finger. */
export const DOCUMENT_BAR = { fine: 37, coarse: 49 } as const;

/** Below this the top bar is compact. */
const SINGLE = 1280;
/** Below this the shell is one column: the Explorer is a drawer. */
const TABLET = 1024;

export interface ShellLayout {
  /** `drawer`: one column; a button in the top bar opens it over the workspace. */
  explorer: 'docked' | 'drawer';
  /** `compact`: one narrow row; the marks switch moves into the Explorer. */
  topBar: 'full' | 'compact';
}

export function shellLayout({ viewport }: { viewport: number }): ShellLayout {
  return {
    explorer: viewport < TABLET ? 'drawer' : 'docked',
    topBar: viewport < SINGLE ? 'compact' : 'full',
  };
}

/** Whether the shell is one column (no sidemap, the Explorer a drawer). */
export const oneColumn = (layout: ShellLayout): boolean => layout.explorer === 'drawer';
