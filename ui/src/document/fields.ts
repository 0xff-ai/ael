// Where each body field of an entity appears on its sheet. The placement table is typed over
// the schema, so a field added to a kind's spec is a compile error here until it is placed;
// `classifyFields` then puts every non-empty field in exactly one of heading, prose, table or
// section.
import type { EntityKind } from '../ael/keys';
import type { Entity, KindBody } from '../ael/schema';
import {
  AssumptionSpec,
  bodyOf,
  ComponentSpec,
  DecisionSpec,
  FlowSpec,
  InterfaceSpec,
  InvariantSpec,
  OperationSpec,
  RequirementSpec,
  StateSpec,
  TradeoffSpec,
} from '../ael/schema';

/**
 * `heading`: under the statement it qualifies. `prose`: a t-body paragraph under a section label,
 * above the table. `table`: a row of the field table. `section`: only a section renderer can show
 * it (see `sections.ts`), so every renderer for the kind must own it.
 */
export type Placement = 'heading' | 'prose' | 'table' | 'section';

type SpecOf<Kind extends EntityKind> = Extract<KindBody, { kind: Kind }>['spec'];

/** A body field name of kind `Kind`. */
export type FieldOf<Kind extends EntityKind> = Extract<keyof SpecOf<Kind>, string>;

type Placements = {
  readonly [Kind in EntityKind]: { readonly [Field in keyof SpecOf<Kind>]-?: Placement };
};

/** The zod schema of each kind's body, the source of truth `PLACEMENT` is checked against. */
export const KIND_SPEC = {
  requirement: RequirementSpec,
  invariant: InvariantSpec,
  component: ComponentSpec,
  interface: InterfaceSpec,
  state: StateSpec,
  operation: OperationSpec,
  flow: FlowSpec,
  decision: DecisionSpec,
  tradeoff: TradeoffSpec,
  assumption: AssumptionSpec,
} as const satisfies Record<EntityKind, { shape: object }>;

export const PLACEMENT: Placements = {
  requirement: {},
  invariant: {
    category: 'table',
    scope: 'table',
    holds_in: 'heading',
    assumes: 'table',
  },
  component: {
    parent: 'table',
    external: 'table',
    uses: 'table',
    forbids: 'table',
    implements: 'table',
    satisfies: 'table',
    preserves: 'table',
  },
  interface: { mechanism: 'table', compatibility: 'prose', preserves: 'table' },
  state: {
    owner: 'table',
    access: 'table',
    derived_from: 'table',
    guarantees: 'table',
    phases: 'section',
    transitions: 'section',
    preserves: 'table',
  },
  operation: {
    owner: 'table',
    exposed_on: 'table',
    calls: 'table',
    reads: 'table',
    writes: 'table',
    pre: 'section',
    post: 'section',
    errors: 'section',
    satisfies: 'table',
    preserves: 'table',
  },
  // The flow line draws triggered_by and recovers above the steps.
  flow: {
    triggered_by: 'section',
    recovers: 'section',
    steps: 'section',
    satisfies: 'table',
    preserves: 'table',
  },
  decision: {
    rejected_alternatives: 'section',
    motivated_by: 'table',
    affects: 'table',
    assumes: 'section',
  },
  // The tradeoff beam draws the sides and via.
  tradeoff: {
    via: 'section',
    sides: 'section',
    assumes: 'table',
  },
  assumption: { if_broken: 'prose' },
};

import type { Density } from '../ael/search';
import { DENSITIES } from '../ael/search';

export { DENSITIES, type Density };

type DensityTable = {
  readonly [Kind in EntityKind]: { readonly [Field in keyof SpecOf<Kind>]-?: Density };
};

/**
 * The least density that writes each body field in the text. Typed like `PLACEMENT`: a field added
 * to a kind's spec is a compile error here until it has a density. `holds_in` is `headline`: a
 * statement without its condition would promise too much. What the spec says in words and what the
 * entity points at are `prose`. One-word facts and a state's lifecycle are `full`.
 */
export const DENSITY: DensityTable = {
  requirement: {},
  invariant: { category: 'full', scope: 'prose', holds_in: 'headline', assumes: 'prose' },
  component: {
    parent: 'prose',
    external: 'full',
    uses: 'prose',
    forbids: 'prose',
    implements: 'prose',
    satisfies: 'prose',
    preserves: 'prose',
  },
  interface: { mechanism: 'full', compatibility: 'prose', preserves: 'prose' },
  state: {
    owner: 'prose',
    access: 'full',
    derived_from: 'prose',
    guarantees: 'prose',
    phases: 'full',
    transitions: 'full',
    preserves: 'prose',
  },
  operation: {
    owner: 'prose',
    exposed_on: 'prose',
    calls: 'prose',
    reads: 'prose',
    writes: 'prose',
    pre: 'prose',
    post: 'prose',
    errors: 'prose',
    satisfies: 'prose',
    preserves: 'prose',
  },
  flow: {
    triggered_by: 'prose',
    recovers: 'prose',
    steps: 'prose',
    satisfies: 'prose',
    preserves: 'prose',
  },
  decision: {
    rejected_alternatives: 'prose',
    motivated_by: 'prose',
    affects: 'prose',
    assumes: 'prose',
  },
  tradeoff: { via: 'prose', sides: 'prose', assumes: 'prose' },
  assumption: { if_broken: 'prose' },
};

/** Whether the text at `density` writes a field of density `field`. */
export const writtenAt = (field: Density, density: Density): boolean =>
  DENSITIES.indexOf(field) <= DENSITIES.indexOf(density);

interface ProseField {
  field: string;
  text: string;
}

/** A field and its engine value, rendered by `FieldValue`. */
export interface FieldRow {
  field: string;
  value: unknown;
}

interface SheetFields {
  /** Non-empty field names written under the statement. */
  heading: string[];
  /** In body order. */
  prose: ProseField[];
  table: FieldRow[];
  /** Non-empty field names the kind's section renders. */
  section: string[];
  /** Non-empty `entity.extra` fields, shown under the subtype's section label. */
  extra: FieldRow[];
}

/** Absent, empty string, empty list and empty object are "no value"; `false` and `0` are values. */
export const isEmptyValue = (value: unknown): boolean =>
  value === undefined ||
  value === null ||
  value === '' ||
  (Array.isArray(value) && value.length === 0) ||
  (typeof value === 'object' &&
    !Array.isArray(value) &&
    value !== null &&
    Object.keys(value).length === 0);

/**
 * Puts each non-empty field in exactly one place. A field the section `owns` goes to the
 * section whatever its placement, so a section that draws a table field (a diagram drawing
 * `reads`) takes it out of the table and no fact is printed twice.
 */
export function classifyFields(
  entity: Pick<Entity, 'body' | 'extra'>,
  owns: readonly string[] = [],
): SheetFields {
  const body = bodyOf(entity.body);
  const placement: Readonly<Record<string, Placement>> = PLACEMENT[body.kind];
  const out: SheetFields = { heading: [], prose: [], table: [], section: [], extra: [] };
  for (const [field, value] of Object.entries(body.spec)) {
    if (isEmptyValue(value)) {
      continue;
    }
    const at = owns.includes(field) ? 'section' : (placement[field] ?? 'table');
    if (at === 'prose' && typeof value === 'string') {
      out.prose.push({ field, text: value });
    } else if (at === 'heading') {
      out.heading.push(field);
    } else if (at === 'section') {
      out.section.push(field);
    } else {
      out.table.push({ field, value });
    }
  }
  for (const [field, value] of Object.entries(entity.extra ?? {})) {
    if (!isEmptyValue(value)) {
      out.extra.push({ field, value });
    }
  }
  return out;
}
