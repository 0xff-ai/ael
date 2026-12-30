import { createMemoryHistory } from '@tanstack/react-router';
import { describe, expect, it } from 'vitest';
import { createWorkbenchRouter } from '../app/router';
import { workspaceChoices } from './api';
import { formatGithubWorkspace } from './github';

const GH = formatGithubWorkspace({ owner: '0xff-ai', repo: 'ael', sha: 'a'.repeat(40) });

describe('workspace switcher', () => {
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
      const router = createWorkbenchRouter({ basepath });
      const history = createMemoryHistory({ initialEntries: [`${basepath}w/${GH}`] });
      router.update({ ...router.options, history });
      const active = router.matchRoutes(router.latestLocation).at(-1)?.params;
      expect(active, basepath).toMatchObject({ ws: GH });
    }
  });
});
