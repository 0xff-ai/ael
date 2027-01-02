// The main column's furniture, shared by every subject: the document (its test id is what
// end-to-end tests read the page through) and its rows: the page's full width, 40 in, one column.
import { useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { createContext, use } from 'react';
import type { ShellSearch } from '../ael/search';
import { shellSearch } from '../ael/search';
import type { ShellLayout } from './frame';
import { oneColumn, shellLayout } from './frame';

const LayoutContext = createContext<ShellLayout>(shellLayout({ viewport: 1704 }));
export const ShellLayoutProvider = LayoutContext.Provider;
export const useShellLayout = (): ShellLayout => use(LayoutContext);

/** Merges a patch into the subject's search params, keeping the scroll. */
export function useSetSearch(): (patch: Partial<ShellSearch>) => void {
  const navigate = useNavigate();
  return (patch) =>
    void navigate({
      to: '.',
      search: (prev) => ({ ...shellSearch.parse(prev), ...patch }),
      resetScroll: false,
    });
}

/**
 * The page's document. Without a `bar` it sets the air above, between and below its rows; under a
 * `bar`, which stays at the page's top while the rest scrolls, `children` set their own.
 */
export function Document({
  children,
  label,
  bar,
}: {
  children: ReactNode;
  label?: string;
  bar?: ReactNode;
}) {
  if (bar === undefined) {
    return (
      <main data-testid="document" aria-label={label} className="flex flex-col gap-8 py-6">
        {children}
      </main>
    );
  }
  return (
    <main data-testid="document" aria-label={label}>
      <div className="sticky top-0 z-10 flex h-(--page-top) items-center border-resting border-b bg-panel px-3">
        {bar}
      </div>
      {children}
    </main>
  );
}

/** One band of the document. */
export function DocumentRow({ main }: { main: ReactNode }) {
  const layout = useShellLayout();
  // One column (the Explorer a drawer): 20 in either side; beside it, 40 in and 24 from the edge.
  return <div className={clsx('min-w-0', oneColumn(layout) ? 'px-5' : 'pr-6 pl-10')}>{main}</div>;
}

/** A subject's heading row: kicker, title, then its controls. */
export function SubjectHeader({
  kicker,
  title,
  quiet = false,
  children,
}: {
  kicker?: string;
  title: ReactNode;
  /** The title is for assistive tech only: the page's own first heading already says it. */
  quiet?: boolean;
  children?: ReactNode;
}) {
  return (
    <header className="flex flex-col gap-1.5">
      {kicker !== undefined && <span className="t-section text-secondary">{kicker}</span>}
      <h1 className={quiet ? 'sr-only' : 't-title'}>{title}</h1>
      {children}
    </header>
  );
}
