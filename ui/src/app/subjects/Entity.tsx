// `/w/$ws/e/$key`: one entity, first and in full (the page density): its sheet with its marks
// under the heading, its margin beside it (or folded into a grounding strip where the column
// does not fit), why it is the way it is, then the entities that follow it in the navigator's
// order. `?view=context` is its agent context instead (`ael inspect <key>`).
import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { historyQuery, useGraph } from '../../ael/api';
import { workspaceLabel } from '../../ael/github';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { bodyOf } from '../../ael/schema';
import type { ShellSearch } from '../../ael/search';
import { carried, shellSearch } from '../../ael/search';
import { titleOf } from '../../ael/title';
import { CapsLabel, ErrorMessage, HazardSwatch, Stamp } from '../../atoms';
import { StubRow } from '../../chrome/StubRow';
import { TradeoffBeam } from '../../diagrams';
import { EntitySheet, GroundingStrip } from '../../document';
import { entitiesOf, orderDocument } from '../../reading/order';
import { HistoryPanel, historyParts } from '../../review';
import { Document, DocumentRow } from '../document';
import { useMarks } from '../marks';
import { DocumentMessage } from '../states';
import { ContextPanel } from './Context';

/** Entities listed after the page, to continue reading. */
const NEXT_SHOWN = 6;

export function EntitySubject({
  ws,
  entityKey,
  search,
}: {
  ws: string;
  entityKey: string;
  search: ShellSearch;
}) {
  const graph = useGraph(ws);
  const detail = graph.get(entityKey);
  if (detail === undefined) {
    return (
      <DocumentMessage>
        <p className="t-body">
          No entity <span className="t-mono">{entityKey}</span> in {workspaceLabel(ws)}.
        </p>
      </DocumentMessage>
    );
  }
  const context = search.view === 'context';
  return (
    <Document label={titleOf(detail.entity).text}>
      {context ? (
        <DocumentRow
          main={<ContextPanel ws={ws} entityKey={entityKey} search={search} key={entityKey} />}
        />
      ) : (
        <EntityPage ws={ws} detail={detail} search={search} />
      )}
    </Document>
  );
}

function EntityPage({
  ws,
  detail,
  search,
}: {
  ws: string;
  detail: ShowEntityDetail;
  search: ShellSearch;
}) {
  const key = keyOf(detail.entity.key);
  return (
    <>
      <DocumentRow
        main={
          <div data-entity-key={key}>
            <EntitySheet
              detail={detail}
              afterHeading={
                <>
                  <EntityMarks ws={ws} entityKey={key} />
                  <GroundingStrip detail={detail} />
                </>
              }
            />
            <HistoryGroup ws={ws} detail={detail} />
          </div>
        }
      />
      <DocumentRow main={<ContinueReading ws={ws} entityKey={key} search={search} />} />
    </>
  );
}

/** The marks that are on, as stamps under the heading; each links to the subject behind it. */
function EntityMarks({ ws, entityKey }: { ws: string; entityKey: string }) {
  const marks = useMarks();
  const findings = marks.health?.get(entityKey);
  const change = marks.diff?.get(entityKey);
  const pins = marks.pinned?.get(entityKey);
  if (findings === undefined && change === undefined && pins === undefined) {
    return null;
  }
  const keep = (prev: unknown) => carried(shellSearch.parse(prev));
  return (
    <div data-marks className="mt-3 flex flex-wrap items-center gap-2">
      {findings !== undefined && (
        <Link
          to="/w/$ws/check"
          params={{ ws }}
          search={keep}
          className="inline-flex items-center gap-1.5"
        >
          <HazardSwatch />
          <span className="t-label">{findings === 1 ? '1 finding' : `${findings} findings`}</span>
        </Link>
      )}
      {change !== undefined && (
        <Link to="/w/$ws/change" params={{ ws }} search={keep}>
          <Stamp tone="direct">{change}</Stamp>
        </Link>
      )}
      {pins !== undefined && <Stamp tone="inherited">pinned: {[...pins].join(', ')}</Stamp>}
    </div>
  );
}

function ContinueReading({
  ws,
  entityKey,
  search,
}: {
  ws: string;
  entityKey: string;
  search: ShellSearch;
}) {
  const graph = useGraph(ws);
  const order = search.order ?? 'layer';
  const sequence = entitiesOf(orderDocument(graph, order));
  const at = sequence.findIndex((d) => keyOf(d.entity.key) === entityKey);
  const next = sequence.slice(at + 1, at + 1 + NEXT_SHOWN);
  if (at === -1 || next.length === 0) {
    return null;
  }
  return (
    <section className="flex flex-col gap-1.5" aria-label="Continue reading">
      <CapsLabel>Continue reading</CapsLabel>
      <div className="flex flex-col">
        {next.map((detail) => (
          <StubRow key={keyOf(detail.entity.key)} detail={detail} showKind />
        ))}
      </div>
    </section>
  );
}

/**
 * Why the entity is the way it is, at the end of its page: its decisions, and what the sheet does
 * not already show (statement, description and rationale are in the heading and prose,
 * assumptions in the sheet's `assumes`, a tradeoff's beam in its section). Not suspending: the
 * page reads without it.
 */
function HistoryGroup({ ws, detail }: { ws: string; detail: ShowEntityDetail }) {
  const key = keyOf(detail.entity.key);
  const { data: history, error } = useQuery(historyQuery(ws, key));
  if (history === undefined) {
    if (error === null) {
      return null;
    }
    return (
      <section aria-label="Why" className="flex flex-col gap-1.5 pt-10">
        <p className="t-body">Could not read the history.</p>
        <ErrorMessage error={error} />
      </section>
    );
  }
  const { spec } = bodyOf(detail.entity.body);
  const assumes = 'assumes' in spec ? (spec.assumes ?? []).map(keyOf) : [];
  const shown = [key, ...assumes];
  if (
    history.git.status === 'disabled' &&
    Object.values(historyParts(history, shown)).every((p) => p.length === 0)
  ) {
    return null;
  }
  // Each part carries its own label (decisions, tradeoffs, history…): no heading over them.
  return (
    <section aria-label="Why" className="flex flex-col pt-10">
      <HistoryPanel
        history={history}
        shown={shown}
        renderTradeoff={(t) => <TradeoffBeam tradeoff={t} />}
      />
    </section>
  );
}
