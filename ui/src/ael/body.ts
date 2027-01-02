// Reading an entity's body and a flow step, without zod: the atlas and the front page's map use
// these, and importing them from `schema.ts` would load the schemas. `schema.ts` re-exports them.

import type {
  AssumptionSpec,
  ComponentSpec,
  DecisionSpec,
  EntityBody,
  EntityRef,
  ExternSpec,
  FlowSpec,
  InterfaceSpec,
  InvariantSpec,
  OperationSpec,
  Regime,
  RequirementSpec,
  StateGuarantees,
  StateSpec,
  TradeoffSpec,
} from './schema';

/** The body as a kind-discriminated pair, for code that switches on kind. */
export type KindBody =
  | { kind: 'requirement'; spec: RequirementSpec }
  | { kind: 'invariant'; spec: InvariantSpec }
  | { kind: 'component'; spec: ComponentSpec }
  | { kind: 'extern'; spec: ExternSpec }
  | { kind: 'interface'; spec: InterfaceSpec }
  | { kind: 'state'; spec: StateSpec }
  | { kind: 'operation'; spec: OperationSpec }
  | { kind: 'flow'; spec: FlowSpec }
  | { kind: 'decision'; spec: DecisionSpec }
  | { kind: 'tradeoff'; spec: TradeoffSpec }
  | { kind: 'assumption'; spec: AssumptionSpec };

type TagOf<Body> = Body extends unknown ? keyof Body : never;

const KIND_OF_TAG: Record<TagOf<EntityBody>, KindBody['kind']> = {
  Requirement: 'requirement',
  Invariant: 'invariant',
  Component: 'component',
  Extern: 'extern',
  Interface: 'interface',
  State: 'state',
  Operation: 'operation',
  Flow: 'flow',
  Decision: 'decision',
  Tradeoff: 'tradeoff',
  Assumption: 'assumption',
};

/** Unwraps the externally tagged body. The engine guarantees the tag matches `key.kind`. */
export function bodyOf(body: EntityBody): KindBody {
  const [[tag, spec]] = Object.entries(body) as [[TagOf<EntityBody>, unknown]];
  return { kind: KIND_OF_TAG[tag], spec } as KindBody;
}

/** The regimes a guarantee is limited to, any one being enough. Empty when it always holds. */
export function regimesOf(body: EntityBody): readonly Regime[] {
  const { kind, spec } = bodyOf(body);
  return kind === 'invariant' ? (spec.holds_in ?? []) : [];
}

/** An entity outside the system: an external dependency it uses and does not own. */
export function isExternal(body: EntityBody): boolean {
  return bodyOf(body).kind === 'extern';
}

/** The component that owns a state or an operation; undefined for every other kind. */
export function ownerOf(body: EntityBody): EntityRef | undefined {
  const { kind, spec } = bodyOf(body);
  return kind === 'state' || kind === 'operation' ? spec.owner : undefined;
}

/** Each answered guarantee with its field name, in the order of the KCL schema. */
export const guaranteeAnswers = (guarantees: StateGuarantees): (readonly [string, string])[] => [
  ['durability', guarantees.durability],
  ['isolation', guarantees.isolation],
  ...(guarantees.freshness === undefined ? [] : [['freshness', guarantees.freshness] as const]),
];
