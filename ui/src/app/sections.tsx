// The sheet's sections as the workbench draws them: the figures in `diagrams/` in place of the
// typeset fallbacks in `document/`. Each figure owns the fields it draws, so they leave the
// field table (an operation's reads and writes are in its blast radius, not in rows).
import { useQuery } from '@tanstack/react-query';
import { contextQuery } from '../ael/api';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf } from '../ael/schema';
import { useScope } from '../atoms';
import {
  BLAST_RADIUS_FIELDS,
  BlastRadius,
  FLOW_LINE_FIELDS,
  FlowLine,
  STATE_RAIL_FIELDS,
  StateRail,
  TRADEOFF_BEAM_FIELDS,
  TradeoffBeam,
} from '../diagrams';
import type { Sections } from '../document';
import {
  OPERATION_CONTRACT_FIELDS,
  OperationContract,
  PhaseStatements,
  sections,
} from '../document';

/** A diagram set in the page's flow, one group's distance below what precedes it. */
function Figure({ children }: { children: React.ReactNode }) {
  return <div className="pt-6">{children}</div>;
}

/** The blast radius, then the contract. The footprint fills in once the envelope is loaded. */
function OperationFigure({ detail }: { detail: ShowEntityDetail }) {
  const { ws } = useScope();
  const key = detail.entity.key;
  const envelope = useQuery(contextQuery(ws, keyOf(key))).data;
  const footprint = envelope?.operation_footprints?.find((f) => keyOf(f.operation) === keyOf(key));
  return (
    <>
      <Figure>
        <BlastRadius operation={detail} footprint={footprint} header={false} />
      </Figure>
      <OperationContract detail={detail} />
    </>
  );
}

function TradeoffFigure({ detail }: { detail: ShowEntityDetail }) {
  const own = detail.tradeoffs?.find((t) => keyOf(t.key) === keyOf(detail.entity.key));
  // The engine parses every tradeoff entity into its own `tradeoffs`; without it, the fallback.
  if (own === undefined) {
    return sections.tradeoff?.render(detail);
  }
  return (
    <Figure>
      <TradeoffBeam tradeoff={own} header={false} />
    </Figure>
  );
}

function StateFigure({ detail }: { detail: ShowEntityDetail }) {
  const body = bodyOf(detail.entity.body);
  // The rail needs stations; transitions alone stay a table.
  if (body.kind !== 'state' || (body.spec.phases ?? []).length === 0) {
    return sections.state?.render(detail);
  }
  return (
    <Figure>
      <StateRail state={detail} header={false} />
      <PhaseStatements detail={detail} />
    </Figure>
  );
}

export const workbenchSections: Sections = {
  // An HTML chart, not a 640-wide figure: the same in every column.
  component: sections.component,
  operation: {
    owns: [...OPERATION_CONTRACT_FIELDS, ...BLAST_RADIUS_FIELDS],
    render: (detail) => <OperationFigure detail={detail} />,
  },
  flow: {
    owns: FLOW_LINE_FIELDS,
    render: (detail) => (
      <Figure>
        <FlowLine flow={detail} header={false} />
      </Figure>
    ),
  },
  state: { owns: STATE_RAIL_FIELDS, render: (detail) => <StateFigure detail={detail} /> },
  tradeoff: {
    owns: TRADEOFF_BEAM_FIELDS,
    drawsRationale: true,
    render: (detail) => <TradeoffFigure detail={detail} />,
  },
};
