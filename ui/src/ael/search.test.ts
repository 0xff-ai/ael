import { describe, expect, it } from 'vitest';
import { marksOf, overlaysOf, shellSearch, withMark, withOverlay } from './search';

// `properties.test.ts` fuzzes the parse (idempotent on arbitrary input, every valid field kept,
// URL round trip), the mark and overlay toggles and the moves between subjects; these are the
// named fields' edges.
describe('shellSearch', () => {
  it('defaults to nothing', () => {
    expect(shellSearch.parse({})).toEqual({});
  });

  it.each([
    ['marks', 'HEALTH;x'],
    ['at', 'not a key'],
    ['at', 'widget.x'],
    ['open', 'component.a,not a key'],
    ['ports', 'yes'],
    ['theme', 'sepia'],
    ['view', 'lens'],
    ['order', 'alphabetical'],
    ['density', 'verbose'],
    ['base', '--output=x'],
    ['head', 'HEAD;rm'],
    ['strict', 'yes'],
    ['rule', 'Drop Table'],
    ['budget', -1],
    ['budget', 1.5],
    ['budget', 10_000_000],
    ['overlays', 'Flows;x'],
    ['spot', 'not a key'],
  ])('drops an invalid %s instead of failing the route', (field, value) => {
    const parsed = shellSearch.parse({
      at: 'state.ael_engine::engine_session',
      [field]: value,
    });
    expect(parsed).toEqual(field === 'at' ? {} : { at: 'state.ael_engine::engine_session' });
  });
});

describe('marks', () => {
  it('reads known marks in a fixed order and ignores the rest', () => {
    expect([...marksOf({ marks: 'locked,bogus,health' })]).toEqual(['health', 'locked']);
    expect(marksOf({}).size).toBe(0);
  });

  it('switches one mark on or off, dropping the field when none is left', () => {
    const diff = withMark({}, 'diff', true);
    expect(diff.marks).toBe('diff');
    expect(withMark(diff, 'health', true).marks).toBe('health,diff');
    expect(withMark(diff, 'diff', false)).toEqual({ marks: undefined });
  });
});

describe('overlays', () => {
  it('defaults to flows and reads named overlays in a fixed order', () => {
    expect([...overlaysOf({})]).toEqual(['flows']);
    expect([...overlaysOf({ overlays: 'trust,bogus,flows' })]).toEqual(['flows', 'trust']);
    expect(overlaysOf({ overlays: 'none' }).size).toBe(0);
  });

  it('switches overlays, leaving the URL bare at the default and saying none when empty', () => {
    const trust = withOverlay({}, 'trust', true);
    expect(trust.overlays).toBe('flows,trust');
    expect(withOverlay(trust, 'trust', false)).toEqual({ overlays: undefined });
    expect(withOverlay({}, 'boundaries', true)).toEqual({ overlays: 'boundaries,flows' });
    expect(withOverlay({}, 'flows', false)).toEqual({ overlays: 'none' });
  });
});
