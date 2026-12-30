import { describe, expect, it } from 'bun:test';
import { END_MARKER, renderCatalog, START_MARKER, spliceCatalog } from './sync-campaign-catalog.ts';

describe('sync-campaign-catalog', () => {
  it('renders sorted open table, escapes pipes, and lists recently closed items', () => {
    const rendered = renderCatalog({
      campaignLabel: 'specgen',
      openIssues: [
        {
          number: 40,
          title: 'Missed glob',
          labels: [{ name: 'specgen' }],
          updated_at: '2026-12-11T09:00:00Z',
        },
        {
          number: 41,
          title: 'Too verbose | Redis',
          labels: [{ name: 'specgen' }, { name: 'area/skill' }, { name: 'lang/c' }],
          updated_at: '2026-12-12T10:00:00Z',
        },
      ],
      recentClosedIssues: [
        { number: 35, title: 'Fixed header', closed_at: '2026-12-10T08:00:00Z' },
      ],
    });

    expect(rendered).toContain('**Open:** 2 · **Closed (last 30d):** 1');
    expect(rendered).toContain(
      '| #41 | Too verbose \\| Redis | `area/skill` `lang/c` | 2026-12-12 |',
    );
    expect(rendered).toContain('| #40 | Missed glob | — | 2026-12-11 |');
    expect(rendered).toContain('- #35 Fixed header _(closed 2026-12-10)_');
    expect(rendered.indexOf('#41')).toBeLessThan(rendered.indexOf('#40'));
  });

  it('splices between markers idempotently without disturbing surrounding prose', () => {
    const rendered = renderCatalog({
      campaignLabel: 'specgen',
      openIssues: [],
      recentClosedIssues: [],
    });
    const initial = `Charter header\n\n${START_MARKER}\nstale\n${END_MARKER}\n\nFooter`;
    const once = spliceCatalog(initial, rendered);
    expect(once).toStartWith('Charter header\n\n');
    expect(once).toEndWith('\n\nFooter');
    expect(spliceCatalog(once, rendered)).toBe(once);
  });
});
