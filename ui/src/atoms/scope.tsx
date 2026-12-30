// The workspace an atom renders in: which graph resolves a key to a title and peek, and what
// a click on a reference does. The workbench provides the live graph; render tests provide a
// fixture graph with inert links.
import type { ReactNode } from 'react';
import { createContext, use } from 'react';
import type { Graph } from '../ael/graph';

export interface Scope {
  ws: string;
  graph: Graph;
  /** `workbench`: refs open the entity page, paths the file's edit contract. `inert`: refs only preview. */
  links: 'workbench' | 'inert';
  /** Open Jump with `query` typed (a glob's directory, say). Absent: globs are plain text. */
  onJump?: (query: string) => void;
}

const ScopeContext = createContext<Scope | null>(null);

export function WorkspaceScope({ children, ...scope }: Scope & { children: ReactNode }) {
  return <ScopeContext value={scope}>{children}</ScopeContext>;
}

/** The enclosing scope, or null outside one (atoms that also render as plain text). */
export const useOptionalScope = (): Scope | null => use(ScopeContext);

/** The enclosing scope. Rendering an atom outside a WorkspaceScope is a programming error. */
export function useScope(): Scope {
  const scope = use(ScopeContext);
  if (scope === null) {
    throw new Error('atom rendered outside <WorkspaceScope>');
  }
  return scope;
}
