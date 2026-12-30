import { describe, expect, it } from 'vitest';
import { registerViews, shellSearch } from './ael/search';
import { atPerspective, definePerspective, findPerspective } from './app/perspective';

describe('Workbench plugin API', () => {
  it('accepts registered perspective ids and preserves map controls', () => {
    const query = definePerspective({
      id: 'query',
      label: 'Query',
      usesMap: true,
      render: () => null,
    });
    registerViews([query.id]);
    try {
      const parsed = shellSearch.parse({ view: 'query', at: 'component.ae' });
      expect(parsed.view).toBe('query');
      expect(parsed.at).toBe('component.ae');

      expect(shellSearch.parse({ view: 'unknown_view' }).view).toBeUndefined();
      expect(findPerspective([query], 'query')?.label).toBe('Query');
      expect(findPerspective([query], 'graph')).toBeUndefined();

      const next = atPerspective(
        { ...parsed, scope: 'component.ae', overlays: 'boundaries' },
        query,
        'component.server',
      );
      expect(next.view).toBe('query');
      expect(next.at).toBe('component.server');
      expect(next.scope).toBe('component.ae');
      expect(next.overlays).toBe('boundaries');
    } finally {
      registerViews([]);
    }
  });
});
