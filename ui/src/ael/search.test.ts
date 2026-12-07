import { describe, expect, it } from 'vitest';
import {
  atDocument,
  atMap,
  atSpec,
  carried,
  marksOf,
  overlaysOf,
  shellSearch,
  withMark,
  withOverlay,
} from './search';

describe('shellSearch', () => {
  it('defaults to nothing', () => {
    expect(shellSearch.parse({})).toEqual({});
  });

  it('keeps every valid field', () => {
    const search = {
      theme: 'dark',
      marks: 'health,locked',
      at: 'operation.ael_engine::run_check',
      view: 'read',
      order: 'component',
      scope: 'component.ael_engine',
      density: 'full',
      base: 'HEAD~1',
      head: 'feat/ui',
      strict: true,
      rule: 'drift/verifier-modified',
      budget: 4000,
      snippets: false,
      raw: true,
    };
    expect(shellSearch.parse(search)).toEqual(search);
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
  ])('drops an invalid %s instead of failing the route', (field, value) => {
    const parsed = shellSearch.parse({
      at: 'state.ael_engine::engine_session',
      [field]: value,
    });
    expect(parsed).toEqual(field === 'at' ? {} : { at: 'state.ael_engine::engine_session' });
  });

  it('drops the retired stack and layout fields of older links', () => {
    expect(
      shellSearch.parse({ pane: 'state.a', trail: ['state.a'], layout: 'focus', theme: 'dark' }),
    ).toEqual({ theme: 'dark' });
  });
});

describe('marks', () => {
  it('reads known marks in a fixed order and ignores the rest', () => {
    expect([...marksOf({ marks: 'locked,bogus,health' })]).toEqual(['health', 'locked']);
    expect(marksOf({}).size).toBe(0);
  });

  it('switches one mark on or off, dropping the field when none is left', () => {
    const on = withMark({}, 'diff', true);
    expect(on.marks).toBe('diff');
    expect(withMark(on, 'health', true).marks).toBe('health,diff');
    expect(withMark(on, 'diff', false)).toEqual({ marks: undefined });
  });
});

describe('carried', () => {
  it('keeps theme, marks and order across subjects, and drops the place and subject controls', () => {
    const search = shellSearch.parse({
      theme: 'dark',
      marks: 'diff',
      at: 'state.a',
      order: 'file',
      base: 'main',
      budget: 0,
      view: 'read',
    });
    expect(carried(search)).toEqual({ theme: 'dark', marks: 'diff', order: 'file' });
    expect(carried(shellSearch.parse({ theme: 'dark', spec: true }))).toEqual({
      theme: 'dark',
      spec: true,
    });
    expect(carried(shellSearch.parse({ theme: 'dark', spec: false }))).toEqual({
      theme: 'dark',
      spec: false,
    });
    expect(atSpec(shellSearch.parse({ theme: 'dark', view: 'read' }), 'component.vdbe')).toEqual({
      theme: 'dark',
      view: 'spec',
      at: 'component.vdbe',
    });
  });
});

describe('the reader’s place', () => {
  it('opens the document at an entity, keeping its density and, within it, its scope', () => {
    const reading = shellSearch.parse({
      view: 'read',
      density: 'full',
      scope: 'component.ael_engine',
      marks: 'health',
    });
    expect(atDocument(reading, 'state.a')).toEqual({
      marks: 'health',
      density: 'full',
      scope: 'component.ael_engine',
      view: 'read',
      at: 'state.a',
    });
    const mapped = shellSearch.parse({ view: 'graph', scope: 'component.ael_engine' });
    expect(atDocument(mapped, 'state.a')).toMatchObject({ view: 'read', scope: undefined });
  });

  it('selects on the System Map, keeping the map’s own controls only from the map', () => {
    const map = shellSearch.parse({
      view: 'graph',
      open: 'all',
      overlays: 'flows',
      spot: 'state.b',
    });
    expect(atMap(map, 'state.a')).toMatchObject({
      view: 'graph',
      at: 'state.a',
      open: 'all',
      overlays: 'flows',
      spot: 'state.b',
    });
    expect(atMap(shellSearch.parse({ view: 'read', density: 'full' }), 'state.a')).toEqual({
      view: 'graph',
      at: 'state.a',
    });
  });

  it('reads open containers as a key list, or all, or none', () => {
    for (const open of ['all', 'none', 'component.a,component.b']) {
      expect(shellSearch.parse({ open }).open).toBe(open);
    }
  });
});

describe('graph params', () => {
  it('keeps the graph view, its overlays and the spotlight root', () => {
    const search = {
      view: 'graph',
      scope: 'component.ael_engine',
      overlays: 'flows,trust',
      spot: 'operation.ael_engine::run_check',
      budget: 1500,
    };
    expect(shellSearch.parse(search)).toEqual(search);
  });

  it.each([
    ['overlays', 'Flows;x'],
    ['spot', 'not a key'],
  ])('drops an invalid %s', (field, value) => {
    expect(shellSearch.parse({ view: 'graph', [field]: value })).toEqual({ view: 'graph' });
  });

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
