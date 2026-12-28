// Reading an entity's body and a flow step, without zod: the atlas and the front page's map use
// these, and importing them from `schema.ts` would load the schemas. `schema.ts` re-exports them.
import type {
  AssumptionSpec,
  ComponentSpec,
  DecisionSpec,
  EntityBody,
  EntityRef,
  FlowSpec,
  FlowStep,
  InterfaceSpec,
  InvariantSpec,
  OperationSpec,
  Regime,
  RequirementSpec,
  StateGuarantees,
  StateSpec,
  StepTarget,
  TradeoffSpec,
} from './schema';

/** The body as a kind-discriminated pair, for code that switches on kind. */
export type KindBody =
  | { kind: 'requirement'; spec: RequirementSpec }
  | { kind: 'invariant'; spec: InvariantSpec }
  | { kind: 'component'; spec: ComponentSpec }
  | { kind: 'interface'; spec: InterfaceSpec }
  | { kind: 'state'; spec: StateSpec }
  | { kind: 'operation'; spec: OperationSpec }
  | { kind: 'flow'; spec: FlowSpec }
  | { kind: 'decision'; spec: DecisionSpec }
  | { kind: 'tradeoff'; spec: TradeoffSpec }
  | { kind: 'assumption'; spec: AssumptionSpec };

/** Unwraps the externally tagged body. The engine guarantees the tag matches `key.kind`. */
export function bodyOf(body: EntityBody): KindBody {
  if ('Requirement' in body) return { kind: 'requirement', spec: body.Requirement };
  if ('Invariant' in body) return { kind: 'invariant', spec: body.Invariant };
  if ('Component' in body) return { kind: 'component', spec: body.Component };
  if ('Interface' in body) return { kind: 'interface', spec: body.Interface };
  if ('State' in body) return { kind: 'state', spec: body.State };
  if ('Operation' in body) return { kind: 'operation', spec: body.Operation };
  if ('Flow' in body) return { kind: 'flow', spec: body.Flow };
  if ('Decision' in body) return { kind: 'decision', spec: body.Decision };
  if ('Tradeoff' in body) return { kind: 'tradeoff', spec: body.Tradeoff };
  return { kind: 'assumption', spec: body.Assumption };
}

/** The regimes a guarantee is limited to, any one being enough. Empty when it always holds. */
export function regimesOf(body: EntityBody): readonly Regime[] {
  const { kind, spec } = bodyOf(body);
  return kind === 'invariant' ? (spec.holds_in ?? []) : [];
}

/** The component that owns a state or an operation; undefined for every other kind. */
export function ownerOf(body: EntityBody): EntityRef | undefined {
  const { kind, spec } = bodyOf(body);
  return kind === 'state' || kind === 'operation' ? spec.owner : undefined;
}

/** Each answered guarantee with its field name, in the order of the KCL schema. */
export const guaranteeAnswers = (g: StateGuarantees): (readonly [string, string])[] => [
  ['durability', g.durability],
  ['isolation', g.isolation],
  ...(g.freshness === undefined ? [] : [['freshness', g.freshness] as const]),
];

export const stepMeta = (
  step: FlowStep,
): { target: StepTarget; action?: string; on_error?: EntityRef } =>
  typeof step === 'object' && 'target' in step
    ? { target: step.target, action: step.action, on_error: step.on_error }
    : { target: step };
