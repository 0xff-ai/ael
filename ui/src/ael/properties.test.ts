import * as hegel from '@hegeldev/hegel';
import * as gs from '@hegeldev/hegel/generators';
import type { UseNavigateResult } from '@tanstack/react-router';
import { defaultParseSearch, defaultStringifySearch } from '@tanstack/react-router';
import { describe, expect, it } from 'vitest';
import type { Section } from '../reading/order';
import { entitiesOf, orderDocument, sectionPath } from '../reading/order';
import { buildGraph } from './graph';
import type { EntityKey, EntityKind } from './keys';
import { byKey, KIND_ORDER, keyOf, parseKey } from './keys';
import type { Edge, EntityBody, ShowEntityDetail } from './schema';
import type { ShellSearch } from './search';
import {
  atDocument,
  atMap,
  atPlace,
  atSpec,
  carried,
  DENSITIES,
  MARKS,
  marksOf,
  navigateToEntity,
  ORDERS,
  OVERLAYS,
  overlaysOf,
  placeForView,
  shellSearch,
  THEMES,
  withMark,
  withOverlay,
} from './search';

const HEGEL_SETTINGS: hegel.Settings = {
  database: hegel.Database.disabled,
  seed: 42n,
  testCases: 60,
};

const entityKindGen = gs.sampledFrom([...KIND_ORDER]);
const idSegmentGen = gs.fromRegex('[a-z][a-z0-9_]{0,8}');
const dotFreeIdGen = gs.fromRegex('[a-z][a-z0-9_:-]{0,14}');
const dottedIdGen = gs
  .arrays(idSegmentGen, { minSize: 1, maxSize: 4 })
  .map((parts) => parts.join('.'));
const entityKeyGen: gs.PrintableGenerator<EntityKey> = gs.record({
  kind: entityKindGen,
  id: gs.oneOf(idSegmentGen, dottedIdGen),
});
const entityKeyStrGen = entityKeyGen.map(keyOf);

const revisionGen = gs.fromRegex('[A-Za-z0-9_.~^/][A-Za-z0-9_.\\-~^/]{0,18}');
const ruleGen = gs.fromRegex('[a-z0-9_./-]{1,24}');
const marksStrGen = gs
  .subsequences([...MARKS])
  .filter((xs) => xs.length > 0)
  .map((xs) => xs.join(','));
const overlaysStrGen = gs.oneOf(
  gs.just('none'),
  gs
    .subsequences([...OVERLAYS])
    .filter((xs) => xs.length > 0)
    .map((xs) => xs.join(',')),
);
const openListGen = gs.oneOf(
  gs.just('all'),
  gs.just('none'),
  gs.arrays(entityKeyStrGen, { minSize: 1, maxSize: 4 }).map((ks) => ks.join(',')),
);

const validShellSearchGen: gs.PrintableGenerator<ShellSearch> = gs.composite((tc) => {
  const out: ShellSearch = {};
  if (tc.draw(gs.booleans())) {
    out.theme = tc.draw(gs.sampledFrom([...THEMES]));
  }
  if (tc.draw(gs.booleans())) {
    out.marks = tc.draw(marksStrGen);
  }
  if (tc.draw(gs.booleans())) {
    out.at = tc.draw(entityKeyStrGen);
  }
  if (tc.draw(gs.booleans())) {
    out.view = tc.draw(gs.sampledFrom(['graph', 'overview', 'read', 'context', 'spec'] as const));
  }
  if (tc.draw(gs.booleans())) {
    out.order = tc.draw(gs.sampledFrom([...ORDERS]));
  }
  if (tc.draw(gs.booleans())) {
    out.scope = tc.draw(entityKeyStrGen);
  }
  if (tc.draw(gs.booleans())) {
    out.overlays = tc.draw(overlaysStrGen);
  }
  if (tc.draw(gs.booleans())) {
    out.open = tc.draw(openListGen);
  }
  if (tc.draw(gs.booleans())) {
    out.ports = tc.draw(gs.booleans());
  }
  if (tc.draw(gs.booleans())) {
    out.spot = tc.draw(entityKeyStrGen);
  }
  if (tc.draw(gs.booleans())) {
    out.density = tc.draw(gs.sampledFrom([...DENSITIES]));
  }
  if (tc.draw(gs.booleans())) {
    out.base = tc.draw(revisionGen);
  }
  if (tc.draw(gs.booleans())) {
    out.head = tc.draw(revisionGen);
  }
  if (tc.draw(gs.booleans())) {
    out.strict = tc.draw(gs.booleans());
  }
  if (tc.draw(gs.booleans())) {
    out.rule = tc.draw(ruleGen);
  }
  if (tc.draw(gs.booleans())) {
    out.contextScope = tc.draw(gs.booleans()) ? 'essential' : 'full';
  }
  if (tc.draw(gs.booleans())) {
    out.snippets = tc.draw(gs.booleans());
  }
  if (tc.draw(gs.booleans())) {
    out.raw = tc.draw(gs.booleans());
  }
  if (tc.draw(gs.booleans())) {
    out.spec = tc.draw(gs.booleans());
  }
  if (tc.draw(gs.booleans())) {
    out.tab = tc.draw(gs.sampledFrom(['contract', 'source'] as const));
  }
  return out;
});

const SHELL_KEYS = [
  'theme',
  'marks',
  'at',
  'view',
  'order',
  'scope',
  'overlays',
  'open',
  'ports',
  'spot',
  'density',
  'base',
  'head',
  'strict',
  'rule',
  'contextScope',
  'snippets',
  'raw',
  'spec',
  'tab',
  'stack',
  'layout',
  'unknown',
] as const;

const arbitraryValueGen = gs.oneOf<unknown>(
  gs.none(),
  gs.just(undefined),
  gs.booleans(),
  gs.integers({ minValue: -100, maxValue: 25_000 }),
  gs.floats({ allowNan: true, allowInfinity: true }),
  gs.text({ maxSize: 30 }),
  entityKeyStrGen,
  gs.sampledFrom([...THEMES, ...ORDERS, ...DENSITIES, 'all', 'none', '-bad', 'operation:colon']),
  gs.arrays(gs.text({ maxSize: 6 }), { maxSize: 3 }),
  gs.record({ nested: gs.integers({ minValue: 0, maxValue: 5 }) }),
);

const arbitraryInputGen = gs.composite<Record<string, unknown>>((tc) => {
  const obj: Record<string, unknown> = {};
  const count = tc.draw(gs.integers({ minValue: 0, maxValue: 10 }));
  for (let i = 0; i < count; i++) {
    const shellKey = tc.draw(gs.sampledFrom([...SHELL_KEYS]));
    obj[shellKey] = tc.draw(arbitraryValueGen);
  }
  return obj;
});

function stubBody(kind: EntityKind): EntityBody {
  const dummyComp = { kind: 'component' as const, id: 'stub' };
  switch (kind) {
    case 'requirement':
      return { Requirement: {} };
    case 'invariant':
      return { Invariant: { category: 'safety' } };
    case 'component':
      return { Component: { external: false } };
    case 'interface':
      return { Interface: { mechanism: 'api' } };
    case 'state':
      return {
        State: {
          access: 'owner_only',
          owner: dummyComp,
          guarantees: { durability: 'Lost on exit.', isolation: 'Whole updates.' },
        },
      };
    case 'operation':
      return { Operation: { owner: dummyComp } };
    case 'flow':
      return { Flow: {} };
    case 'decision':
      return { Decision: {} };
    case 'tradeoff':
      return { Tradeoff: {} };
    case 'assumption':
      return { Assumption: { if_broken: 'breaks' } };
  }
}

function collectSectionIds(sections: readonly Section[]): string[] {
  return sections.flatMap((s) => [s.id, ...collectSectionIds(s.sections)]);
}

function hasNonEmptySections(sections: readonly Section[]): boolean {
  return sections.every(
    (section) =>
      (section.lead !== undefined || section.items.length > 0 || section.sections.length > 0) &&
      hasNonEmptySections(section.sections),
  );
}

function syntheticGraphGen(allowCycles: boolean) {
  return gs.composite((tc) => {
    const entityCount = tc.draw(gs.integers({ minValue: 0, maxValue: 14 }));
    const details: ShowEntityDetail[] = [];
    const components: EntityKey[] = [];
    const interfaces: EntityKey[] = [];
    const filePool = ['a.ael', 'b.ael', 'sub/c.ael'];

    for (let i = 0; i < entityCount; i++) {
      const kind = tc.draw(entityKindGen);
      const id = `e${i}`;
      const key: EntityKey = { kind, id };
      if (kind === 'component') {
        components.push(key);
      }
      if (kind === 'interface') {
        interfaces.push(key);
      }
      const hasLoc = tc.draw(gs.booleans());
      const loc = hasLoc
        ? {
            file: tc.draw(gs.sampledFrom(filePool)),
            line: tc.draw(gs.integers({ minValue: 1, maxValue: 200 })),
          }
        : undefined;
      details.push({
        entity: {
          key,
          title: `Entity ${i}`,
          statement: `Statement ${i}`,
          body: stubBody(kind),
          loc,
        },
        outgoing: [],
        incoming: [],
      });
    }

    const byKeyMap = new Map(details.map((d) => [keyOf(d.entity.key), d]));
    const addEdge = (edge: Edge) => {
      byKeyMap.get(keyOf(edge.src))?.outgoing?.push(edge);
      byKeyMap.get(keyOf(edge.dst))?.incoming?.push(edge);
    };

    const danglingComp: EntityKey = { kind: 'component', id: 'missing_comp' };
    const danglingIface: EntityKey = { kind: 'interface', id: 'missing_iface' };

    // Component parent edges: acyclic (only link to strictly earlier component) or cyclic (any).
    for (let i = 0; i < components.length; i++) {
      const comp = components[i];
      if (comp === undefined) {
        continue;
      }
      const mode = tc.draw(gs.integers({ minValue: 0, maxValue: 3 }));
      if (mode === 1) {
        addEdge({ src: comp, dst: danglingComp, rel: 'parent' });
      } else if (mode === 2 && (allowCycles ? components.length > 0 : i > 0)) {
        const maxIdx = allowCycles ? components.length - 1 : i - 1;
        const parentIdx = tc.draw(gs.integers({ minValue: 0, maxValue: maxIdx }));
        const parent = components[parentIdx];
        if (parent !== undefined) {
          addEdge({ src: comp, dst: parent, rel: 'parent' });
        }
      }
      // Component implements edges (known or dangling), half of them onto the first interface so
      // that several components implement one and the first in graph order must win.
      if (interfaces.length > 0 && tc.draw(gs.booleans())) {
        const named = tc.draw(gs.booleans())
          ? interfaces[0]
          : interfaces[tc.draw(gs.integers({ minValue: 0, maxValue: interfaces.length - 1 }))];
        const dst = tc.draw(gs.booleans()) ? (named ?? danglingIface) : danglingIface;
        addEdge({ src: comp, dst, rel: 'implements' });
      }
    }

    // `owner` edges (state, operation) to known or dangling component.
    for (const detail of details) {
      const { kind } = detail.entity.key;
      if (kind === 'state' || kind === 'operation') {
        const mode = tc.draw(gs.integers({ minValue: 0, maxValue: 2 }));
        if (mode === 1) {
          addEdge({ src: detail.entity.key, dst: danglingComp, rel: 'owner' });
        } else if (mode === 2 && components.length > 0) {
          const target =
            components[tc.draw(gs.integers({ minValue: 0, maxValue: components.length - 1 }))];
          if (target !== undefined) {
            addEdge({ src: detail.entity.key, dst: target, rel: 'owner' });
          }
        }
      }
    }

    return buildGraph({ view: 'query', query: '', matches: details });
  });
}

describe('Hegel properties: shellSearch', () => {
  it('parse is idempotent and never throws on arbitrary untyped input', () =>
    hegel.test((tc) => {
      const raw = tc.draw(arbitraryInputGen, 'raw');
      const once = shellSearch.parse(raw);
      const twice = shellSearch.parse(once);
      expect(twice).toEqual(once);
    }, HEGEL_SETTINGS));

  it('preserves every valid ShellSearch field unchanged', () =>
    hegel.test((tc) => {
      const valid = tc.draw(validShellSearchGen, 'valid');
      expect(shellSearch.parse(valid)).toEqual(valid);
    }, HEGEL_SETTINGS));

  it('rejects leading-dash git revisions while allowing trailing-dash revisions', () =>
    hegel.test((tc) => {
      const rev = tc.draw(revisionGen, 'rev');
      expect(shellSearch.parse({ base: `-${rev}` }).base).toBeUndefined();
      expect(shellSearch.parse({ head: `-${rev}` }).head).toBeUndefined();
      expect(shellSearch.parse({ base: `${rev}-` }).base).toBe(`${rev}-`);
    }, HEGEL_SETTINGS));

  it('round-trips valid ShellSearch through TanStack Router stringifySearch/parseSearch', () =>
    hegel.test((tc) => {
      const valid = tc.draw(validShellSearchGen, 'valid');
      const qs = defaultStringifySearch(valid);
      const reparsed = shellSearch.parse(defaultParseSearch(qs));
      expect(reparsed).toEqual(valid);
    }, HEGEL_SETTINGS));

  it('withMark and marksOf preserve canonical order and toggle cleanly', () =>
    hegel.test((tc) => {
      const base = tc.draw(validShellSearchGen, 'base');
      const mark = tc.draw(gs.sampledFrom([...MARKS]), 'mark');
      const enabled = withMark(base, mark, true);
      expect(marksOf(enabled).has(mark)).toBe(true);
      expect(withMark(enabled, mark, true)).toEqual(enabled);
      expect([...marksOf(enabled)]).toEqual(MARKS.filter((m) => marksOf(enabled).has(m)));
      const disabled = withMark(enabled, mark, false);
      expect(marksOf(disabled).has(mark)).toBe(false);
      expect(withMark(disabled, mark, false)).toEqual(disabled);
    }, HEGEL_SETTINGS));

  it('withOverlay and overlaysOf keep default set bare and empty set as "none"', () =>
    hegel.test((tc) => {
      const base = tc.draw(validShellSearchGen, 'base');
      const overlay = tc.draw(gs.sampledFrom([...OVERLAYS]), 'overlay');
      const enabled = withOverlay(base, overlay, true);
      expect(overlaysOf(enabled).has(overlay)).toBe(true);
      const disabled = withOverlay(enabled, overlay, false);
      expect(overlaysOf(disabled).has(overlay)).toBe(false);
      let empty = disabled;
      for (const knownOverlay of OVERLAYS) {
        empty = withOverlay(empty, knownOverlay, false);
      }
      expect(empty.overlays).toBe('none');
      expect(overlaysOf(empty).size).toBe(0);
      const restored = withOverlay(empty, 'flows', true);
      expect(restored.overlays).toBeUndefined();
    }, HEGEL_SETTINGS));
});

describe('Hegel properties: parseKey / keyOf / byKey', () => {
  it('round-trips every EntityKind and dot-containing id through keyOf/parseKey', () =>
    hegel.test((tc) => {
      const key = tc.draw(entityKeyGen, 'key');
      expect(parseKey(keyOf(key))).toEqual(key);
    }, HEGEL_SETTINGS));

  it('rejects colon-separated kind:id strings (UI parseKey differs from Rust)', () =>
    hegel.test((tc) => {
      const kind = tc.draw(entityKindGen, 'kind');
      const id = tc.draw(dotFreeIdGen, 'id');
      expect(parseKey(`${kind}:${id}`)).toBeNull();
    }, HEGEL_SETTINGS));

  it('rejects strings with missing dot, empty kind, empty id, or unknown kind', () =>
    hegel.test((tc) => {
      const bad = tc.draw(
        gs.oneOf(
          gs.just(''),
          dotFreeIdGen,
          entityKindGen.map((k) => `${k}X`),
          dotFreeIdGen.map((id) => `.${id}`),
          entityKindGen.map((k) => `${k}.`),
          gs
            .tuples(gs.fromRegex('unknown_[a-z]{1,6}'), idSegmentGen)
            .map(([k, id]) => `${k}.${id}`),
        ),
        'bad',
      );
      expect(parseKey(bad)).toBeNull();
    }, HEGEL_SETTINGS));

  it('byKey is a strict total order respecting KIND_ORDER then lexicographic id', () =>
    hegel.test((tc) => {
      const firstKey = tc.draw(entityKeyGen, 'a');
      const secondKey = tc.draw(entityKeyGen, 'b');
      const thirdKey = tc.draw(entityKeyGen, 'c');
      expect(byKey(firstKey, firstKey)).toBe(0);
      expect(Math.sign(byKey(firstKey, secondKey)) + Math.sign(byKey(secondKey, firstKey))).toBe(0);
      if (byKey(firstKey, secondKey) <= 0 && byKey(secondKey, thirdKey) <= 0) {
        expect(byKey(firstKey, thirdKey)).toBeLessThanOrEqual(0);
      }
      if (firstKey.kind !== secondKey.kind) {
        expect(Math.sign(byKey(firstKey, secondKey))).toBe(
          Math.sign(KIND_ORDER.indexOf(firstKey.kind) - KIND_ORDER.indexOf(secondKey.kind)),
        );
      } else if (firstKey.id !== secondKey.id) {
        expect(Math.sign(byKey(firstKey, secondKey))).toBe(firstKey.id < secondKey.id ? -1 : 1);
      }
      // Explicitly exercise same-kind tie-breaking regardless of random kind collisions.
      const sameKindB: EntityKey = { kind: firstKey.kind, id: `${firstKey.id}_z` };
      expect(byKey(firstKey, sameKindB)).toBeLessThan(0);
      expect(byKey(sameKindB, firstKey)).toBeGreaterThan(0);
    }, HEGEL_SETTINGS));
});

describe('Hegel properties: orderDocument', () => {
  it('sectionPath finds every entity, ending at the section that places it', () =>
    hegel.test((tc) => {
      const graph = tc.draw(syntheticGraphGen(false), 'graph');
      for (const order of ORDERS) {
        const sections = orderDocument(graph, order);
        for (const { entity } of graph.all) {
          const key = keyOf(entity.key);
          const path = sectionPath(sections, key);
          expect(path.length, `${order} ${key}`).toBeGreaterThan(0);
          expect(sections).toContain(path[0]);
          for (let i = 1; i < path.length; i++) {
            expect(path[i - 1]?.sections).toContain(path[i]);
          }
          for (const section of path) {
            expect(section.id, 'an element id stem').toMatch(/^\S+$/);
            expect(section.title).not.toBe('');
          }
          const last = path.at(-1);
          const lead = last?.lead;
          const held = last?.items.some((d) => keyOf(d.entity.key) === key) ?? false;
          expect(
            (lead !== undefined && keyOf(lead.entity.key) === key) || held,
            `${order} ${key} is placed by its last section`,
          ).toBe(true);
        }
      }
    }, HEGEL_SETTINGS));

  it('component order nests an owned entity under the component its edges name', () =>
    hegel.test((tc) => {
      const graph = tc.draw(syntheticGraphGen(false), 'graph');
      const sections = orderDocument(graph, 'component');
      const components = graph.byKind('component');
      /** The component an entity belongs to by the graph's edges: its own, or the first implementer. */
      const home = (key: EntityKey): EntityKey | undefined => {
        switch (key.kind) {
          case 'state':
          case 'operation':
            return graph.outgoing(key, 'owner')[0]?.dst;
          case 'interface':
            return components.find((component) =>
              graph
                .outgoing(component.entity.key, 'implements')
                .some((e) => keyOf(e.dst) === keyOf(key)),
            )?.entity.key;
          default:
            return undefined;
        }
      };
      for (const { entity } of graph.all) {
        if (entity.key.kind === 'component') {
          continue;
        }
        const owner = home(entity.key);
        const path = sectionPath(sections, keyOf(entity.key));
        const last = path.at(-1);
        if (owner !== undefined && graph.get(owner) !== undefined) {
          expect(last?.lead?.entity.key, `${keyOf(entity.key)} nests under its owner`).toEqual(
            owner,
          );
          expect(last?.items.map((d) => keyOf(d.entity.key))).toContain(keyOf(entity.key));
        } else {
          // No known home: the loose facet, whose sections have no lead.
          expect(path.every((s) => s.lead === undefined)).toBe(true);
        }
      }
    }, HEGEL_SETTINGS));

  it('places every entity exactly once across all 3 orders on acyclic adversarial graphs', () =>
    hegel.test((tc) => {
      const graph = tc.draw(syntheticGraphGen(false), 'graph');
      const expectedKeys = graph.all.map((d) => keyOf(d.entity.key)).sort();

      for (const order of ORDERS) {
        const sections = orderDocument(graph, order);
        const placed = entitiesOf(sections).map((d) => keyOf(d.entity.key));
        expect(new Set(placed).size).toBe(placed.length);
        expect(placed.toSorted()).toEqual(expectedKeys);
        expect(hasNonEmptySections(sections)).toBe(true);
        const ids = collectSectionIds(sections);
        expect(new Set(ids).size).toBe(ids.length);
      }

      // Acyclic components with a known parent must nest directly under that parent section.
      const compSections = orderDocument(graph, 'component');
      for (const component of graph.byKind('component')) {
        const parent = graph.outgoing(component.entity.key, 'parent')[0]?.dst;
        const path = sectionPath(compSections, keyOf(component.entity.key));
        if (parent !== undefined && graph.get(parent) !== undefined) {
          expect(path.at(-2)?.lead?.entity.key).toEqual(parent);
        } else {
          expect(path).toHaveLength(1);
        }
      }
    }, HEGEL_SETTINGS));

  it('file order groups by source path, paths and lines ascending, unlocated entities last', () =>
    hegel.test((tc) => {
      const graph = tc.draw(syntheticGraphGen(false), 'graph');
      const sections = orderDocument(graph, 'file');
      const named = sections.filter((s) => s.file !== undefined && s.file !== null);
      const paths = [
        ...new Set(
          graph.all.flatMap((d) => (d.entity.loc === undefined ? [] : [d.entity.loc.file])),
        ),
      ];
      expect(named.map((s) => s.file)).toEqual(paths.toSorted());
      for (const section of named) {
        expect(section.title).toBe(section.file);
        for (const detail of section.items) {
          expect(detail.entity.loc?.file).toBe(section.file);
        }
        const lines = section.items.map((d) => d.entity.loc?.line ?? 0);
        expect(lines).toEqual(lines.toSorted((a, b) => a - b));
      }
      // Only entities the engine gave no location need the unplaced section; they keep graph order.
      const unplaced = sections.filter((s) => s.file === null);
      expect(unplaced).toHaveLength(sections.length - named.length);
      expect(unplaced.flatMap((s) => s.items).map((d) => keyOf(d.entity.key))).toEqual(
        graph.all.filter((d) => d.entity.loc === undefined).map((d) => keyOf(d.entity.key)),
      );
      expect(entitiesOf(sections)).toHaveLength(graph.all.length);
    }, HEGEL_SETTINGS));

  it('places every entity exactly once across all 3 orders even on cyclic parent graphs', () =>
    hegel.test((tc) => {
      const graph = tc.draw(syntheticGraphGen(true), 'graph');
      const expectedKeys = graph.all.map((d) => keyOf(d.entity.key)).sort();

      for (const order of ORDERS) {
        const sections = orderDocument(graph, order);
        const placed = entitiesOf(sections).map((d) => keyOf(d.entity.key));
        expect(new Set(placed).size).toBe(placed.length);
        expect(placed.toSorted()).toEqual(expectedKeys);
        expect(hasNonEmptySections(sections)).toBe(true);
        const ids = collectSectionIds(sections);
        expect(new Set(ids).size).toBe(ids.length);
      }
    }, HEGEL_SETTINGS));
});

describe('Hegel properties: moves between subjects', () => {
  const target = 'state.engine_session';
  /** A control of the map or the check, which no move may carry to another subject. */
  const foreign = [
    'base',
    'head',
    'strict',
    'rule',
    'overlays',
    'open',
    'spot',
    'ports',
    'contextScope',
    'snippets',
    'tab',
  ] as const;

  it('carries the theme, marks, order and spec pane, and lands on the subject', () =>
    hegel.test((tc) => {
      const base = tc.draw(validShellSearchGen, 'base');
      const moved = carried(base);
      expect(Object.keys(moved).sort()).toEqual(
        ['theme', 'marks', 'order', ...(base.spec === undefined ? [] : ['spec'])].sort(),
      );
      for (const field of ['theme', 'marks', 'order'] as const) {
        expect(moved[field]).toEqual(base[field]);
      }

      const reading = { ...base, view: 'read' as const, scope: target, density: 'full' as const };
      const doc = atDocument(reading, target);
      expect(doc.view).toBe('read');
      expect(doc.at).toBe(target);
      expect(doc.density).toBe('full');
      // A document keeps its scope only when it was already reading that scope.
      expect(doc.scope).toBe(target);
      expect(atDocument({ ...reading, view: 'graph' }, target).scope).toBeUndefined();
      // The map keeps its own controls only when the move starts on the map.
      expect(atMap(reading, target).view).toBe('graph');
      expect(atMap(reading, target).at).toBe(target);
      for (const control of foreign) {
        expect(control in doc, `${control} must not ride along to the document`).toBe(false);
        expect(
          control in atSpec(reading, target),
          `${control} must not ride along to the spec`,
        ).toBe(false);
      }
      for (const control of [
        'overlays',
        'open',
        'spot',
        'ports',
        'contextScope',
        'snippets',
      ] as const) {
        expect(
          control in atMap(reading, target),
          `${control} must not ride along from a document`,
        ).toBe(false);
      }
      const onMap = atMap(
        { ...reading, view: 'graph', scope: target, overlays: 'trust', open: 'all' },
        target,
      );
      expect(onMap).toMatchObject({ scope: target, overlays: 'trust', open: 'all' });
      expect(atSpec(reading, target).view).toBe('spec');
      expect(atSpec(reading, target).at).toBe(target);
      expect(atPlace(reading, 'map', target)).toEqual(atMap(reading, target));
      expect(atPlace(reading, 'document', target)).toEqual(atDocument(reading, target));
      expect(atPlace(reading, 'spec', target)).toEqual(atSpec(reading, target));
    }, HEGEL_SETTINGS));

  it('maps built-in views to places and routes entity navigation in-place or to the entity page', () => {
    expect(placeForView('graph')).toBe('map');
    expect(placeForView('read')).toBe('document');
    expect(placeForView('spec')).toBe('spec');
    expect(placeForView('overview')).toBeUndefined();
    expect(placeForView(undefined)).toBeUndefined();

    const calls: unknown[] = [];
    const record = ((opts: unknown) => {
      calls.push(opts);
      return Promise.resolve();
    }) as unknown as UseNavigateResult<string>;
    const base: ShellSearch = { theme: 'dark', marks: 'health', view: 'graph', open: 'all' };

    navigateToEntity(record, {
      ws: 'self',
      key: target,
      place: 'map',
      parse: () => base,
    });
    const [inPlace] = calls as [
      {
        to: string;
        params: Record<string, string>;
        resetScroll?: boolean;
        search: (prev: unknown) => ShellSearch;
      },
    ];
    expect(inPlace.to).toBe('/w/$ws');
    expect(inPlace.params).toEqual({ ws: 'self' });
    expect(inPlace.resetScroll).toBe(false);
    expect(inPlace.search(base)).toEqual(atMap(base, target));

    navigateToEntity(record, {
      ws: 'self',
      key: target,
      place: undefined,
      parse: () => base,
    });
    const [, toPage] = calls as [
      unknown,
      {
        to: string;
        params: Record<string, string>;
        resetScroll?: boolean;
        search: (prev: unknown) => ShellSearch;
      },
    ];
    expect(toPage.to).toBe('/w/$ws/e/$key');
    expect(toPage.params).toEqual({ ws: 'self', key: target });
    expect('resetScroll' in toPage).toBe(false);
    expect(toPage.search(base)).toEqual(carried(base));

    navigateToEntity(record, {
      ws: 'self',
      key: target,
      place: 'document',
      parse: () => base,
      atCustomPlace: (s, k) => ({ ...carried(s), view: 'custom', at: k }),
    });
    const [, , custom] = calls as [
      unknown,
      unknown,
      {
        to: string;
        params: Record<string, string>;
        resetScroll?: boolean;
        search: (prev: unknown) => ShellSearch;
      },
    ];
    expect(custom.to).toBe('/w/$ws');
    expect(custom.resetScroll).toBe(false);
    expect(custom.search(base)).toEqual({ ...carried(base), view: 'custom', at: target });
  });
});
