import { z } from 'zod';
import type {
  ComponentForbid,
  ComponentUse,
  EntityKey,
  FlowTrigger,
  ResolvedAnchor,
  SourceAnchor,
} from './schema.generated';
import { EdgeRel, Rule, ShowReport } from './schema.generated';

export * from './schema.generated';
export {
  EntityKind as EntityKindSchema,
  Step as FlowStep,
} from './schema.generated';
export type EntityRef = EntityKey;
export type VerifierRef = SourceAnchor;
export type AnchorPinKind = NonNullable<ResolvedAnchor['pinned']>;

type ShowVariant = (typeof ShowReport.options)[number];

function showView<View extends ShowReport['view']>(view: View) {
  const variant = ShowReport.options.find(
    (option): option is Extract<ShowVariant, z.ZodType<{ view: View }>> =>
      option.shape.view.value === view,
  );
  if (!variant) {
    throw new Error(`Missing ShowReport view ${view}`);
  }
  return variant;
}

export const GraphReport = showView('query');
export type GraphReport = z.infer<typeof GraphReport>;

/** The core relations in declaration order. An extension relation is any other string. */
export const CORE_EDGE_RELS = EdgeRel.options[0].options;

export type CoreEdgeRel = (typeof CORE_EDGE_RELS)[number];

type RulePrefix<Id> = Id extends `${infer Prefix}/${string}` ? Prefix : never;
export type RuleCategory = RulePrefix<Rule>;
export const RuleCategory = z.enum([
  ...new Set(
    Rule.options.map((rule) => {
      const [category] = rule.split('/') as [RuleCategory];
      return category;
    }),
  ),
]);

export const usedTarget = ({ kind, id }: ComponentUse): EntityRef => ({ kind, id });
export const triggerSource = ({ kind, id }: FlowTrigger): EntityRef => ({ kind, id });
export const forbidTarget = ({ kind, id }: ComponentForbid): EntityRef => ({ kind, id });
export const isExplained = (forbid: ComponentForbid): boolean =>
  forbid.per !== undefined || forbid.reason !== undefined;

export { bodyOf, guaranteeAnswers, type KindBody, ownerOf } from './body';
