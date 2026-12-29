import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const html = readFileSync(join(import.meta.dirname, '../../index.html'), 'utf8');
const scriptMatch = /<script>\s*([\s\S]*?)<\/script>/.exec(html);
const rawScript = scriptMatch?.[1];
if (rawScript === undefined) throw new Error('inline theme script not found in ui/index.html');
const script: string = rawScript;

function runThemeScript({
  exported,
  search,
  hash,
  prefersDark = false,
}: {
  exported: boolean;
  search: string;
  hash: string;
  prefersDark?: boolean;
}): string | undefined {
  const dataset: { theme?: string } = {};
  const fakeDocument = {
    querySelector: (sel: string) => (exported && sel === 'meta[name="ael-snapshot"]' ? {} : null),
    documentElement: { dataset },
  };
  const fakeLocation = { search, hash };
  const fakeMatchMedia = (query: string) => ({
    matches: prefersDark && query === '(prefers-color-scheme: dark)',
  });
  new Function('document', 'location', 'matchMedia', script)(
    fakeDocument,
    fakeLocation,
    fakeMatchMedia,
  );
  return dataset.theme;
}

describe('index.html pre-paint theme pinning', () => {
  it('parses exported hash query and location.search independently without double-? corruption', () => {
    expect(
      runThemeScript({
        exported: true,
        search: '?utm_source=hn',
        hash: '#/w/self?theme=dark',
        prefersDark: false,
      }),
    ).toBe('dark');

    expect(
      runThemeScript({
        exported: true,
        search: '?theme=light',
        hash: '#/w/self?view=overview',
        prefersDark: true,
      }),
    ).toBe('light');

    expect(
      runThemeScript({
        exported: true,
        search: '?utm_source=hn',
        hash: '#/w/self/file/.ael/system.k?theme=dark#L65-L70',
        prefersDark: false,
      }),
    ).toBe('dark');

    expect(
      runThemeScript({
        exported: true,
        search: '?theme=dark',
        hash: '#/w/self?theme=light',
        prefersDark: true,
      }),
    ).toBe('light');
  });

  it('ignores the hash fragment on non-exported pages and falls back to system preference', () => {
    expect(
      runThemeScript({
        exported: false,
        search: '?utm_source=hn',
        hash: '#/w/self?theme=dark',
        prefersDark: false,
      }),
    ).toBe('light');

    expect(
      runThemeScript({
        exported: false,
        search: '?theme=dark',
        hash: '#/w/self?theme=light',
        prefersDark: false,
      }),
    ).toBe('dark');

    expect(
      runThemeScript({
        exported: true,
        search: '',
        hash: '#/w/self',
        prefersDark: true,
      }),
    ).toBe('dark');
  });

  it('includes a noscript fallback message', () => {
    expect(html).toContain(
      '<noscript>The AEL Workbench needs JavaScript to browse this repository.</noscript>',
    );
  });
});
