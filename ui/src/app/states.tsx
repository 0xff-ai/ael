// Loading and failure in the document column. No spinners: a note appears only when reading
// takes longer than PENDING_MS, and failures are a plain sentence naming what went wrong.
import { type ErrorComponentProps, useRouterState } from '@tanstack/react-router';
import { type ReactNode, useEffect, useState } from 'react';
import { ApiError } from '../ael/api';

/** Quiet period before a pending note shows; the router's `pendingMs` uses the same value. */
export const PENDING_MS = 300;

function ReadingNote() {
  return <p className="t-note">Reading the spec…</p>;
}

/** `ReadingNote` after PENDING_MS: the fallback for Suspense inside a rendered page. */
export function DelayedReading() {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setShown(true), PENDING_MS);
    return () => clearTimeout(timer);
  }, []);
  return shown ? <ReadingNote /> : null;
}

/** Engine and server errors as text; anything else is a bug and is shown as such. */
export function ErrorMessage({ error }: { error: unknown }) {
  if (error instanceof ApiError) {
    if (error.code === 'snapshot_unavailable') return <p className="t-note">{error.message}</p>;
    return (
      <div className="flex flex-col gap-1">
        <p className="t-body whitespace-pre-wrap">{error.message}</p>
        <span className="t-mono-s">{error.code}</span>
      </div>
    );
  }
  return <p className="t-body">{error instanceof Error ? error.message : String(error)}</p>;
}

/** The document column's slot, for states rendered where a page would be. */
export function DocumentMessage({ children }: { children: ReactNode }) {
  return (
    <main data-testid="document" className="min-w-0 py-6 pl-10 max-lg:px-4">
      <div className="max-w-[640px]">{children}</div>
    </main>
  );
}

export function PageError({ error }: ErrorComponentProps) {
  return (
    <DocumentMessage>
      <ErrorMessage error={error} />
    </DocumentMessage>
  );
}

export function PagePending() {
  return (
    <DocumentMessage>
      <ReadingNote />
    </DocumentMessage>
  );
}

export function PageNotFound() {
  const path = useRouterState({ select: (s) => s.location.pathname });
  return (
    <DocumentMessage>
      <p className="t-body">
        Nothing at <span className="t-mono">{path}</span>.
      </p>
    </DocumentMessage>
  );
}

/**
 * The frame without a graph (it is loading or failed): the bar and the empty panels, so a
 * workspace that cannot be read still looks like the workbench.
 */
function FrameShell({ children }: { children: ReactNode }) {
  return (
    <div className="grid min-h-dvh grid-rows-[40px_36px_1fr] lg:min-w-[1280px]">
      <div className="flex h-10 items-center bg-bar px-4">
        <span className="t-strong tracking-[0.04em] text-on-bar">AEL</span>
      </div>
      <div className="border-resting border-b bg-panel" />
      <div className="flex">
        <div className="w-[336px] shrink-0 bg-panel max-lg:hidden" />
        <DocumentMessage>{children}</DocumentMessage>
      </div>
    </div>
  );
}

export function WorkspaceError({ error }: ErrorComponentProps) {
  return (
    <FrameShell>
      <ErrorMessage error={error} />
    </FrameShell>
  );
}

export function WorkspacePending() {
  const path = useRouterState({ select: (s) => s.location.pathname });
  const compilingInBrowser = path.startsWith('/w/gh-') || path.startsWith('/gh/');
  return (
    <FrameShell>
      {compilingInBrowser ? (
        <p className="t-note">Compiling repository in browser…</p>
      ) : (
        <ReadingNote />
      )}
    </FrameShell>
  );
}
