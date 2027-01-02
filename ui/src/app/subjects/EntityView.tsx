// One entity in full: its sheet with its marks under the heading, what refers to it, why it is the
// way it is, its code and tests, beside another view its `.ael` declaration, then its history. It fills its host: the entity's page, or the pane
// and the sheet that open beside the document and the map.
import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import type { ReactNode } from 'react';
import { useMemo, useRef } from 'react';
import { historyQuery } from '../../ael/api';
import { keyOf } from '../../ael/keys';
import type { ShowEntityDetail } from '../../ael/schema';
import { bodyOf } from '../../ael/schema';
import { carried, shellSearch } from '../../ael/search';
import {
  ErrorMessage,
  HazardSwatch,
  isForbidRel,
  Mono,
  RefHandlerProvider,
  Stamp,
  useScope,
} from '../../atoms';
import { useElementSize } from '../../atoms/useElementSize';
import { TradeoffBeam } from '../../diagrams';
import { Declaration, EntitySheet, SectionsProvider, sections } from '../../document';
import { RefList, Row, Rows } from '../../document/layout';
import { referencedBy } from '../../document/references';
import { CodeSection } from '../../reading/CodeSection';
import { holdersOf } from '../../reading/order';
import { HistoryPanel } from '../../review';
import { MAIN_WIDTH } from '../frame';
import { useMarks } from '../marks';
import { workbenchSections } from '../sections';
import { SectionLinks, useSectionNames } from './SectionLinks';

/**
 * `compact`: beside a view it belongs to, under that page's own heading. It then holds the entity's
 * declaration, which the page shows in the pane beside it.
 */
export function EntityView({
  ws,
  detail,
  compact = false,
}: {
  ws: string;
  detail: ShowEntityDetail;
  compact?: boolean;
}) {
  const { graph } = useScope();
  const key = keyOf(detail.entity.key);
  const holders = useMemo(() => holdersOf(graph, key), [graph, key]);
  return (
    <>
      <EntitySheet
        detail={detail}
        holders={holders}
        compact={compact}
        afterHeading={<EntityMarks ws={ws} entityKey={key} />}
      />
      <BesideSheet detail={detail} />
      <HistoryGroup ws={ws} detail={detail} declares={compact} />
    </>
  );
}

/**
 * The entity view beside the page it was selected on. It scrolls on its own, and a reference in it
 * selects what it names. Over it, links to its sections. `actions`: what the page can do with the entity, over the view.
 */
export function EntityInspector({
  ws,
  detail,
  onSelect,
  actions,
}: {
  ws: string;
  detail: ShowEntityDetail;
  onSelect: (key: string) => void;
  actions?: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const width = useElementSize(ref)?.w ?? 0;
  const names = useSectionNames(ref);
  const key = keyOf(detail.entity.key);
  return (
    <RefHandlerProvider value={{ open: onSelect }}>
      {/* The diagrams are 640 wide: a pane narrower than a page's column reads the typeset ones. */}
      <SectionsProvider value={width < MAIN_WIDTH ? sections : workbenchSections}>
        <div ref={ref} className="flex min-h-0 flex-1 flex-col">
          <SectionLinks hostRef={ref} names={names} />
          <div
            // Another entity starts at its top, with nothing of the last one unfolded.
            key={key}
            data-inspected={key}
            className="min-h-0 flex-1 scroll-pt-10 overflow-y-auto overscroll-contain px-5 pt-4 pb-10"
          >
            {actions !== undefined && <div className="pb-4">{actions}</div>}
            <EntityView ws={ws} detail={detail} compact />
          </div>
        </div>
      </SectionsProvider>
    </RefHandlerProvider>
  );
}

const TRUST = ['privilege', 'integrity', 'confidentiality'] as const;

/**
 * What the sheet leaves out: the entity's trust, then the relations that arrive at it. A component's
 * figure draws those, and the decisions that affect an entity follow in full.
 */
function BesideSheet({ detail }: { detail: ShowEntityDetail }) {
  const trust = TRUST.flatMap((name) => {
    const level = detail.security_binding?.[name];
    return level === undefined ? [] : [{ name, level }];
  });
  const arriving =
    detail.entity.key.kind === 'component' || detail.entity.key.kind === 'extern'
      ? []
      : referencedBy(detail.incoming ?? []);
  if (trust.length === 0 && arriving.length === 0) {
    return null;
  }
  return (
    <div className="flex flex-col gap-1.5 pt-6">
      {trust.length > 0 && (
        <Rows>
          {trust.map(({ name, level }) => (
            <Row key={name} label={name} field={`trust.${name}`}>
              <Mono>{level}</Mono>
            </Row>
          ))}
        </Rows>
      )}
      {arriving.length > 0 && (
        <Rows>
          {arriving.map(({ rel, phrase, refs }) => {
            const tone = isForbidRel(rel) ? 'forbid' : undefined;
            return (
              <Row key={rel} label={phrase} tone={tone}>
                <RefList keys={refs} tone={tone} />
              </Row>
            );
          })}
        </Rows>
      )}
    </div>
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

/**
 * Why the entity is the way it is, its code, then its history: its decisions and what the sheet does
 * not already show (statement, description and rationale are in the heading and prose, assumptions
 * in the sheet's `assumes`, a tradeoff's beam in its section). Not suspending: the page reads
 * without the history.
 */
function HistoryGroup({
  ws,
  detail,
  declares,
}: {
  ws: string;
  detail: ShowEntityDetail;
  /** Show the entity's `.ael` declaration over its history. */
  declares: boolean;
}) {
  const key = keyOf(detail.entity.key);
  const { data: history, error } = useQuery(historyQuery(ws, key));
  const { loc } = detail.entity;
  const code = (
    <>
      <CodeSection detail={detail} />
      {declares && loc !== undefined && loc.line > 0 && <Declaration ws={ws} loc={loc} />}
    </>
  );
  if (history === undefined) {
    return (
      <div className="flex flex-col gap-7 pt-10">
        {code}
        {error !== null && (
          <section aria-label="Why" className="flex flex-col gap-1.5">
            <p className="t-body">Could not read the history.</p>
            <ErrorMessage error={error} />
          </section>
        )}
      </div>
    );
  }
  const { spec } = bodyOf(detail.entity.body);
  const assumes = 'assumes' in spec ? (spec.assumes ?? []).map(keyOf) : [];
  // Each part carries its own label (decisions, tradeoffs, history…): no heading over them.
  return (
    <section aria-label="Why" className="flex flex-col pt-10">
      <HistoryPanel
        history={history}
        shown={[key, ...assumes]}
        renderTradeoff={(t) => <TradeoffBeam tradeoff={t} />}
      >
        {code}
      </HistoryPanel>
    </section>
  );
}
