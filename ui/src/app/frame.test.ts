import { describe, expect, it } from 'vitest';
import { oneColumn, SINGLE, shellLayout, TABLET } from './frame';

describe('the shell', () => {
  it('docks the Explorer from 1024', () => {
    for (const viewport of [TABLET, 1280, 1440, 1704]) {
      expect(shellLayout({ viewport }).explorer).toBe('docked');
      expect(oneColumn(shellLayout({ viewport }))).toBe(false);
    }
  });

  it('is one column below 1024: the Explorer a drawer, the top bar compact', () => {
    expect(shellLayout({ viewport: TABLET - 1 })).toEqual({
      explorer: 'drawer',
      topBar: 'compact',
    });
    expect(oneColumn(shellLayout({ viewport: 390 }))).toBe(true);
  });

  it('keeps the top bar full from 1280', () => {
    expect(shellLayout({ viewport: SINGLE - 1 }).topBar).toBe('compact');
    expect(shellLayout({ viewport: SINGLE }).topBar).toBe('full');
  });
});
