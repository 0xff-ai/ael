import { afterEach, describe, expect, it, vi } from 'vitest';
import { createWorkbenchRouter } from '../app/router';
import { workspaceChoices } from './api';
import { formatGithubWorkspace } from './github';

const GH = formatGithubWorkspace({ owner: '0xff-ai', repo: 'ael', sha: 'a'.repeat(40) });

/** The `ws` the shell route resolves for `path`, when the Workbench is mounted at `basepath`. */
function routeWorkspace(path: string, basepath: string): string | undefined {
  // `matchRoutes` takes the path below the base path, as the router strips it from the location.
  const matches = createWorkbenchRouter({ basepath }).matchRoutes(path);
  const params = matches.at(-1)?.params as { ws?: string } | undefined;
  return params?.ws;
}

describe('workspace switcher', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('appends the active GitHub workspace the served list does not carry', () => {
    expect(workspaceChoices(['self', 'redis'], GH)).toEqual(['self', 'redis', GH]);
  });

  it('keeps the served list when it already carries the workspace', () => {
    expect(workspaceChoices(['self', GH], GH)).toEqual(['self', GH]);
    expect(workspaceChoices(['self', 'redis'], 'redis')).toEqual(['self', 'redis']);
  });

  it('derives the active workspace from the route, not the served pathname', () => {
    // GitHub Pages serves the Workbench under `/ael/`, where the pathname never starts with `/w/`.
    for (const basepath of ['/', '/ael/']) {
      vi.stubGlobal('location', { pathname: `${basepath}w/${GH}` });
      const active = routeWorkspace(`/w/${GH}`, basepath);
      expect(active).toBe(GH);
      expect(workspaceChoices(['self', 'redis'], active ?? '')).toContain(GH);
    }
  });
});
