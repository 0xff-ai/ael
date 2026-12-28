import { z } from 'zod';
import {
  type ComponentForbid,
  type ComponentUse,
  EdgeRel,
  type EntityKey,
  type ResolvedAnchor,
  Rule,
  ShowReport,
  type SourceAnchor,
} from './schema.generated';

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

export const useTarget = (u: ComponentUse): EntityRef => ('target' in u ? u.target : u);
export const forbidTarget = ({ kind, id }: ComponentForbid): EntityRef => ({ kind, id });
export const isExplained = (f: ComponentForbid): boolean =>
  f.per !== undefined || f.reason !== undefined || f.allow_explicit_type_only_imports === true;

export { bodyOf, type KindBody, stepMeta } from './body';
