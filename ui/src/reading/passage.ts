// An entity as labelled fields in one order, and which of them the text writes at each density. A
// title, a statement and when it holds are no fields: every density writes them.
import { fieldLabel, words } from '../ael/labels';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { STATE_RAIL_FIELDS } from '../diagrams/StateRail.layout';
import type { Density } from '../document/fields';
import { DENSITY, isEmptyValue, writtenAt } from '../document/fields';
import type { RelGroup } from './relations';
import { REL_ORDER, relationGroups } from './relations';

/** One labelled field of an entity. */
export interface Field {
  /** `body.<name>`, `<dir>.<rel>` for a relation that is no body field, or a name of its own. */
  id: string;
  label: string;
  /** The least density at which the text writes it. */
  density: Density;
  /** What the relation it holds points at. */
  group?: RelGroup;
}

/** Said with the title: the condition under the statement, and `External` in the kind. */
const IN_HEAD: ReadonlySet<string> = new Set(['holds_in', 'external']);
const TRUST = ['privilege', 'integrity', 'confidentiality'] as const;

/** Body fields in the order the text gives them. */
const BODY_ORDER: readonly string[] = [
  ...new Set([
    // In words.
    'guarantees',
    'pre',
    'post',
    'errors',
    'rejected_alternatives',
    'if_broken',
    'compatibility',
    // A lifecycle, a sequence from what starts it, two sides.
    ...STATE_RAIL_FIELDS,
    'triggered_by',
    'steps',
    'recovers',
    'sides',
    // One word each.
    'mechanism',
    'access',
    'category',
    ...REL_ORDER,
  ]),
];

/** The fields a state's rail draws. The text has the rail in their place at full density. */
export const RAIL_FIELDS: ReadonlySet<string> = new Set(
  STATE_RAIL_FIELDS.map((name) => `body.${name}`),
);

/** The non-empty body fields of `detail`. */
function bodyFields(detail: ShowEntityDetail, groups: readonly RelGroup[]): Field[] {
  const { kind, spec } = bodyOf(detail.entity.body);
  const densities: Readonly<Record<string, Density>> = DENSITY[kind];
  const place = (name: string): number => {
    const at = BODY_ORDER.indexOf(name);
    return at === -1 ? BODY_ORDER.length : at;
  };
  return Object.entries(spec)
    .filter(([name, value]) => !IN_HEAD.has(name) && !isEmptyValue(value))
    .map(([name]) => name)
    .toSorted((a, b) => place(a) - place(b))
    .map((name) => ({
      id: `body.${name}`,
      label: fieldLabel(name),
      density: densities[name] ?? 'full',
      group: groups.find((group) => group.dir === 'out' && group.rel === name),
    }));
}

const relationField = (group: RelGroup, density: Density): Field => ({
  id: group.id,
  label: group.verb,
  density,
  group,
});

/** What the engine binds to `detail`: its code, what verifies it, what nothing verifies, its trust. */
function boundFields({ impl_binding: impl, security_binding: trust }: ShowEntityDetail): Field[] {
  const bound: [id: string, label: string, value: unknown][] = [
    ['code', 'code', impl?.code],
    ['verifiers', 'verified by', impl?.verifiers],
    ['gaps', 'unverified gaps', impl?.gaps],
    ...TRUST.map((name): [string, string, unknown] => [`trust.${name}`, name, trust?.[name]]),
  ];
  return bound
    .filter(([, , value]) => !isEmptyValue(value))
    .map(([id, label]) => ({ id, label, density: 'full' }));
}

/**
 * Every field `detail` has a value for, each once, in the order every view gives them: its own words,
 * facts and relations, what is bound to it, then what points at it and its history.
 */
export function fieldsOf(detail: ShowEntityDetail): Field[] {
  const { entity } = detail;
  const groups = relationGroups(detail);
  const spec: Readonly<Record<string, unknown>> = bodyOf(entity.body).spec;
  const said = (rel: string): boolean =>
    !isEmptyValue(spec[rel]) ||
    !isEmptyValue(entity.extra?.[rel]) ||
    // The decision a component forbids a dependency by stands with that dependency.
    (rel === 'forbids_per' && !isEmptyValue(spec.forbids));
  const extended = Object.values(entity.extra ?? {}).some((value) => !isEmptyValue(value));
  return [
    ...(['description', 'rationale'] as const)
      .filter((name) => !isEmptyValue(entity[name]))
      .map(
        (name): Field => ({
          id: name,
          label: name,
          // A decision is what was chosen and why: its statement alone is half of it.
          density: name === 'rationale' && entity.key.kind === 'decision' ? 'headline' : 'prose',
        }),
      ),
    ...bodyFields(detail, groups),
    ...groups
      .filter((group) => group.dir === 'out' && !said(group.rel))
      .map((group) => relationField(group, 'prose')),
    ...(extended
      ? [{ id: 'extra', label: words(entity.subtype ?? 'extension'), density: 'full' } as const]
      : []),
    ...boundFields(detail),
    ...groups.filter((group) => group.dir === 'in').map((group) => relationField(group, 'full')),
    ...(entity.loc === undefined
      ? []
      : [{ id: 'history', label: 'history', density: 'full' } as const]),
  ];
}

/** The fields of `detail` that the text writes under the statement at `density`. */
export const passage = (detail: ShowEntityDetail, density: Density): Field[] =>
  fieldsOf(detail).filter((field) => writtenAt(field.density, density));
