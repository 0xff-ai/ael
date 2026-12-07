// The main column's furniture, shared by every subject: the document (its test id is what
// end-to-end tests read the page through) and its rows: text 640 wide, 40 in, one column.
import { useNavigate } from '@tanstack/react-router';
import { createContext, type ReactNode, use } from 'react';
import { type ShellSearch, shellSearch } from '../ael/search';
import { oneColumn, type ShellLayout, shellLayout } from './frame';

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

export function Document({ children, label }: { children: ReactNode; label?: string }) {
  return (
    <main data-testid="document" aria-label={label} className="flex flex-col gap-8 py-6">
      {children}
    </main>
  );
}

/** One band of the document. */
export function DocumentRow({ main }: { main: ReactNode }) {
  const layout = useShellLayout();
  // One column (the Explorer a drawer): the text fills the screen, 20 in either side.
  const fluid = oneColumn(layout);
  return (
    <div className="flex">
      <div className={`min-w-0 shrink ${fluid ? 'w-full px-5' : 'w-[704px] pr-6 pl-10'}`}>
        <div className="max-w-[640px]">{main}</div>
      </div>
    </div>
  );
}

/** A subject's heading row: caps kicker, title, then its controls. */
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
      {kicker !== undefined && <span className="t-caps text-secondary">{kicker}</span>}
      <h1 className={quiet ? 'sr-only' : 't-title'}>{title}</h1>
      {children}
    </header>
  );
}
