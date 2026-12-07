import { z } from 'zod';
import {
  type AssumptionSpec,
  type ComponentForbid,
  type ComponentSpec,
  type ComponentUse,
  type ConfigSpec,
  type ConstraintSpec,
  type DecisionSpec,
  EdgeRel,
  type EntityBody,
  type EntityKey,
  type FlowSpec,
  type InterfaceSpec,
  type InvariantSpec,
  type MeasureSpec,
  type OperationSpec,
  type RequirementSpec,
  type ResolvedAnchor,
  Rule,
  ShowReport,
  type StateSpec,
  type Step,
  type StepTarget,
  type TradeoffSpec,
} from './schema.generated';

export * from './schema.generated';
export {
  EntityKind as EntityKindSchema,
  Step as FlowStep,
} from './schema.generated';
export type EntityRef = EntityKey;
export type AnchorLockKind = NonNullable<ResolvedAnchor['locked']>;
type FlowStep = Step;

type ShowVariant = (typeof ShowReport.options)[number];

function showView<View extends ShowReport['view']>(view: View) {
  const variant = ShowReport.options.find(
    (option): option is Extract<ShowVariant, z.ZodType<{ view: View }>> =>
      option.shape.view.value === view,
  );
  if (!variant) throw new Error(`Missing ShowReport view ${view}`);
  return variant;
}

export const GraphReport = showView('query');
export type GraphReport = z.infer<typeof GraphReport>;

/** The core relations in declaration order. An extension relation is any other string. */
export const CORE_EDGE_RELS = EdgeRel.options[0].options;

export type CoreEdgeRel = (typeof CORE_EDGE_RELS)[number];

type RulePrefix<Slug> = Slug extends `${infer Prefix}/${string}` ? Prefix : never;
export type RuleCategory = RulePrefix<Rule>;
export const RuleCategory = z.enum([
  ...new Set(Rule.options.map((rule) => rule.split('/')[0] as RuleCategory)),
]);

/** The body as a kind-discriminated pair, for code that switches on kind. */
export type KindBody =
  | { kind: 'requirement'; spec: RequirementSpec }
  | { kind: 'constraint'; spec: ConstraintSpec }
  | { kind: 'invariant'; spec: InvariantSpec }
  | { kind: 'measure'; spec: MeasureSpec }
  | { kind: 'component'; spec: ComponentSpec }
  | { kind: 'interface'; spec: InterfaceSpec }
  | { kind: 'state'; spec: StateSpec }
  | { kind: 'operation'; spec: OperationSpec }
  | { kind: 'flow'; spec: FlowSpec }
  | { kind: 'config'; spec: ConfigSpec }
  | { kind: 'decision'; spec: DecisionSpec }
  | { kind: 'tradeoff'; spec: TradeoffSpec }
  | { kind: 'assumption'; spec: AssumptionSpec };

/** Unwraps the externally tagged body. The engine guarantees the tag matches `key.kind`. */
export function bodyOf(body: EntityBody): KindBody {
  if ('Requirement' in body) return { kind: 'requirement', spec: body.Requirement };
  if ('Constraint' in body) return { kind: 'constraint', spec: body.Constraint };
  if ('Invariant' in body) return { kind: 'invariant', spec: body.Invariant };
  if ('Measure' in body) return { kind: 'measure', spec: body.Measure };
  if ('Component' in body) return { kind: 'component', spec: body.Component };
  if ('Interface' in body) return { kind: 'interface', spec: body.Interface };
  if ('State' in body) return { kind: 'state', spec: body.State };
  if ('Operation' in body) return { kind: 'operation', spec: body.Operation };
  if ('Flow' in body) return { kind: 'flow', spec: body.Flow };
  if ('Config' in body) return { kind: 'config', spec: body.Config };
  if ('Decision' in body) return { kind: 'decision', spec: body.Decision };
  if ('Tradeoff' in body) return { kind: 'tradeoff', spec: body.Tradeoff };
  return { kind: 'assumption', spec: body.Assumption };
}

export const useTarget = (u: ComponentUse): EntityRef => ('target' in u ? u.target : u);
export const forbidTarget = (f: ComponentForbid): EntityRef => ('target' in f ? f.target : f);

export const stepMeta = (
  step: FlowStep,
): { target: StepTarget; action?: string; on_error?: EntityRef } =>
  typeof step === 'object' && 'target' in step
    ? { target: step.target, action: step.action, on_error: step.on_error }
    : { target: step };
