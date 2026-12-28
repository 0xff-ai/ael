// Where each body field of an entity appears on its sheet. The placement table is typed over
// the schema, so a field added to a kind's spec is a compile error here until it is placed;
// `classifyFields` then puts every non-empty field in exactly one of heading, prose, table or
// section.
import type { EntityKind } from '../ael/keys';
import {
  AssumptionSpec,
  bodyOf,
  ComponentSpec,
  ConstraintSpec,
  DecisionSpec,
  type Entity,
  FlowSpec,
  InterfaceSpec,
  InvariantSpec,
  type KindBody,
  MeasureSpec,
  OperationSpec,
  RequirementSpec,
  StateSpec,
  TradeoffSpec,
} from '../ael/schema';

/**
 * `heading`: under the statement it qualifies. `prose`: a t-body paragraph under a caps label,
 * above the table. `table`: a row of the field table. `section`: only a section renderer can show
 * it (see `sections.ts`), so every renderer for the kind must own it.
 */
export type Placement = 'heading' | 'prose' | 'table' | 'section';

type SpecOf<K extends EntityKind> = Extract<KindBody, { kind: K }>['spec'];

/** A body field name of kind `K`. */
export type FieldOf<K extends EntityKind> = Extract<keyof SpecOf<K>, string>;

type Placements = {
  readonly [K in EntityKind]: { readonly [F in keyof SpecOf<K>]-?: Placement };
};

/** The zod schema of each kind's body, the source of truth `PLACEMENT` is checked against. */
export const KIND_SPEC = {
  requirement: RequirementSpec,
  constraint: ConstraintSpec,
  invariant: InvariantSpec,
  measure: MeasureSpec,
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
  requirement: { bounds: 'table' },
  constraint: {
    category: 'table',
    scope: 'table',
    holds_in: 'heading',
    bounds: 'table',
  },
  invariant: {
    category: 'table',
    scope: 'table',
    holds_in: 'heading',
    bounds: 'table',
    assumes: 'table',
  },
  measure: { scope: 'table', unit: 'table' },
  component: {
    parent: 'table',
    external: 'table',
    visibility: 'table',
    runtime: 'table',
    uses: 'table',
    forbids: 'table',
    implements: 'table',
    consumes: 'table',
    satisfies: 'table',
    preserves: 'table',
  },
  interface: { mechanism: 'table', compatibility: 'prose', delivery: 'prose', preserves: 'table' },
  state: {
    component: 'table',
    form: 'table',
    persistence: 'table',
    access: 'table',
    concurrency: 'table',
    derived_from: 'table',
    invalidation: 'prose',
    consistency: 'prose',
    phases: 'section',
    transitions: 'section',
    preserves: 'table',
  },
  operation: {
    component: 'table',
    interface: 'table',
    calls: 'table',
    effects: 'section',
    reads: 'table',
    writes: 'table',
    pre: 'section',
    post: 'section',
    errors: 'section',
    satisfies: 'table',
    preserves: 'table',
  },
  // The flow line draws trigger, watches and recovers above the steps.
  flow: {
    mode: 'table',
    trigger: 'section',
    watches: 'section',
    recovers: 'section',
    steps: 'section',
    effects: 'table',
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
  assumption: { if_broken: 'prose', status: 'table' },
};

/**
 * Densities, sparsest first: each writes inline every field whose density is at or below it.
 * `headline` is the peek (the statement and when it holds), `prose` the words a person wrote (the
 * reading default), `full` everything (the entity page).
 */
import { DENSITIES, type Density } from '../ael/search';

export { DENSITIES, type Density };

type DensityTable = {
  readonly [K in EntityKind]: { readonly [F in keyof SpecOf<K>]-?: Density };
};

/**
 * The least density that writes each body field inline. Typed like `PLACEMENT`: a field added
 * to a kind's spec is a compile error here until it has a density. Written words (prose fields,
 * contracts as sentences, rejected alternatives) are `prose`; structure, references and
 * diagrammed fields are `full`. `holds_in` is `headline`: a statement without its condition would
 * promise too much.
 */
export const DENSITY: DensityTable = {
  requirement: { bounds: 'full' },
  constraint: { category: 'full', scope: 'full', holds_in: 'headline', bounds: 'full' },
  invariant: {
    category: 'full',
    scope: 'full',
    holds_in: 'headline',
    bounds: 'full',
    assumes: 'full',
  },
  measure: { scope: 'full', unit: 'full' },
  component: {
    parent: 'full',
    external: 'full',
    visibility: 'full',
    runtime: 'full',
    uses: 'full',
    forbids: 'full',
    implements: 'full',
    consumes: 'full',
    satisfies: 'full',
    preserves: 'full',
  },
  interface: { mechanism: 'full', compatibility: 'prose', delivery: 'prose', preserves: 'full' },
  state: {
    component: 'full',
    form: 'full',
    persistence: 'full',
    access: 'full',
    concurrency: 'full',
    derived_from: 'full',
    invalidation: 'prose',
    consistency: 'prose',
    phases: 'full',
    transitions: 'full',
    preserves: 'full',
  },
  operation: {
    component: 'full',
    interface: 'full',
    calls: 'full',
    effects: 'full',
    reads: 'full',
    writes: 'full',
    pre: 'prose',
    post: 'prose',
    errors: 'prose',
    satisfies: 'full',
    preserves: 'full',
  },
  flow: {
    mode: 'full',
    trigger: 'full',
    watches: 'full',
    recovers: 'full',
    steps: 'full',
    effects: 'full',
    satisfies: 'full',
    preserves: 'full',
  },
  decision: {
    rejected_alternatives: 'prose',
    motivated_by: 'full',
    affects: 'full',
    assumes: 'full',
  },
  tradeoff: { via: 'full', sides: 'full', assumes: 'full' },
  assumption: { if_broken: 'prose', status: 'full' },
};

/** Whether `density` writes a field of density `field` inline. */
export const inlineAt = (field: Density, density: Density): boolean =>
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
  /** Non-empty `entity.extra` fields, shown under the subtype's caps label. */
  extra: FieldRow[];
}

/** Absent, empty string, empty list and empty object are "no value"; `false` and `0` are values. */
export const isEmptyValue = (v: unknown): boolean =>
  v === undefined ||
  v === null ||
  v === '' ||
  (Array.isArray(v) && v.length === 0) ||
  (typeof v === 'object' && !Array.isArray(v) && v !== null && Object.keys(v).length === 0);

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
    if (isEmptyValue(value)) continue;
    const at = owns.includes(field) ? 'section' : (placement[field] ?? 'table');
    if (at === 'prose' && typeof value === 'string') out.prose.push({ field, text: value });
    else if (at === 'heading') out.heading.push(field);
    else if (at === 'section') out.section.push(field);
    else out.table.push({ field, value });
  }
  for (const [field, value] of Object.entries(entity.extra ?? {})) {
    if (!isEmptyValue(value)) out.extra.push({ field, value });
  }
  return out;
}

/** `derived_from` -> `derived from`: engine field names as labels. */
export const fieldLabel = (field: string): string => field.replaceAll('_', ' ');
