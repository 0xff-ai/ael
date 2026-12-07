// The one seam through which the diagrams enter the sheet. `sections` holds the typeset
// renderers; the app overrides a kind (flow -> FlowLine, state -> StateRail, tradeoff ->
// TradeoffBeam) with `SectionsProvider`.
import { createContext, createElement, type ReactNode, use } from 'react';
import type { EntityKind } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { BoundaryChart } from './BoundaryChart';
import { BOUNDARY_CHART_FIELDS } from './BoundaryChart.layout';
import type { FieldOf } from './fields';
import {
  ConfigSection,
  DecisionSection,
  FlowSection,
  OperationSection,
  StateSection,
  TradeoffSection,
} from './SectionViews';

/**
 * Draws one kind's section, below the field table. `owns` names every body field `render`
 * shows: it must include each field `PLACEMENT` marks `section` for the kind (the sheet shows
 * those nowhere else), and any table field it lists leaves the table, so the page prints
 * each fact once. `render` must show every owned field that is non-empty.
 */
interface SectionRenderer<K extends EntityKind = EntityKind> {
  owns: readonly FieldOf<K>[];
  /** `render` shows the entity's rationale, so the sheet leaves its own rationale group out. */
  drawsRationale?: boolean;
  render: (detail: ShowEntityDetail) => ReactNode;
}

export type Sections = { readonly [K in EntityKind]?: SectionRenderer<K> };

/** What `OperationContract` draws: the operation's contract without its effects and gates. */
export const OPERATION_CONTRACT_FIELDS = [
  'pre',
  'post',
  'errors',
] as const satisfies readonly FieldOf<'operation'>[];

export const sections: Sections = {
  component: {
    owns: BOUNDARY_CHART_FIELDS,
    render: (detail) => createElement(BoundaryChart, { detail }),
  },
  operation: {
    owns: [...OPERATION_CONTRACT_FIELDS, 'effects', 'when'],
    render: (detail) => createElement(OperationSection, { detail }),
  },
  flow: {
    owns: ['trigger', 'watches', 'recovers', 'steps'],
    render: (detail) => createElement(FlowSection, { detail }),
  },
  state: {
    owns: ['phases', 'transitions'],
    render: (detail) => createElement(StateSection, { detail }),
  },
  config: {
    owns: ['values', 'default'],
    render: (detail) => createElement(ConfigSection, { detail }),
  },
  decision: {
    owns: ['rejected_alternatives', 'assumes'],
    render: (detail) => createElement(DecisionSection, { detail }),
  },
  tradeoff: {
    owns: ['via', 'sides'],
    render: (detail) => createElement(TradeoffSection, { detail }),
  },
};

const SectionsContext = createContext<Sections>(sections);

/** Overrides the given kinds' sections for everything below; other kinds keep the enclosing ones. */
export function SectionsProvider({ value, children }: { value: Sections; children: ReactNode }) {
  const enclosing = use(SectionsContext);
  return createElement(SectionsContext, { value: { ...enclosing, ...value } }, children);
}

export const useSections = (): Sections => use(SectionsContext);
