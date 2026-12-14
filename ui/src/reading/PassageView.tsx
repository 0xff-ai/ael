// An entity as a passage: DocItem's title treatment around the inline fields (FieldView, in
// document mode; one-value fields gathered into fact lines), then its findings and its relation
// lines. A plain click on any reference in it opens that entity in place, below (`Inline`).
import type { ReactNode } from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { Diagnostic, ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { RefHandlerProvider } from '../atoms';
import { linkedTo, packsFor } from '../packs/model';
import { RecordNotes } from '../packs/ui/RecordNotes';
import { chipLine } from './chips';
import { DocItem } from './DocItem';
import { Facts, FieldView, isFact } from './FieldView';
import { RelationLines, useExpanding } from './Inline';
import type { Design } from './options';
import { type FieldId, type Placement, passage } from './passage';
import { RelationChips } from './RelationChips';

export interface PassageProps {
  detail: ShowEntityDetail;
  graph: Graph;
  placement: Placement;
  design: Pick<Design, 'item' | 'mark' | 'chip' | 'cnt' | 'arr'>;
  findings: readonly Diagnostic[];
  selected: boolean;
  number?: string;
  lead?: 2 | 3 | 4;
  /** True when the enclosing section does not already name this entity's kind. */
  showKind?: boolean;
  /** Title clicked (target undefined) or a digest part clicked. */
  onOpen?: (target?: string) => void;
  /** Relation lines list what points at the entity too (no margin shows it). Default: yes. */
  incoming?: boolean;
}

/** Inline fields typeset; consecutive one-value fields share a line. */
function PassageBody({ detail, fields }: { detail: ShowEntityDetail; fields: readonly FieldId[] }) {
  const runs: (FieldId | FieldId[])[] = [];
  for (const f of fields) {
    const last = runs.at(-1);
    if (isFact(detail, f)) {
      if (Array.isArray(last)) last.push(f);
      else runs.push([f]);
    } else runs.push(f);
  }
  return (
    <>
      {runs.map(
        (r): ReactNode =>
          Array.isArray(r) ? (
            <Facts key={r.join()} d={detail} fields={r} />
          ) : (
            <div key={r} data-field={r}>
              <FieldView d={detail} field={r} mode="doc" />
            </div>
          ),
      )}
    </>
  );
}

export function Passage({
  detail,
  graph,
  placement,
  design,
  findings,
  selected,
  number,
  lead,
  showKind,
  onOpen,
  incoming = true,
}: PassageProps) {
  const { inline, folded } = passage(detail, placement);
  const key = keyOf(detail.entity.key);
  const expanding = useExpanding(graph, [key], incoming);
  // The verdict stays in sight; the relations read as quiet lines below.
  const state = chipLine(design.cnt, detail, graph, findings, new Set());
  const groups = folded.flatMap((f) => f.groups).filter((g) => incoming || g.dir === 'out');
  const notes =
    linkedTo(packsFor(graph), graph, key).length > 0 ? (
      <RecordNotes entity={key} limit={3} />
    ) : null;
  const digest =
    state.runs.length === 0 &&
    groups.length === 0 &&
    expanding.opened === null &&
    notes === null ? undefined : (
      <div className="flex flex-col gap-1.5">
        {state.runs.length > 0 && (
          <RelationChips
            line={state}
            style={design.chip}
            arrow={design.arr}
            label={`Findings on ${titleOf(detail.entity).text}`}
            onPick={(t) => onOpen?.(t)}
          />
        )}
        <RelationLines groups={groups} />
        {notes}
        {expanding.opened}
      </div>
    );
  return (
    <RefHandlerProvider value={expanding.handler}>
      <DocItem
        detail={detail}
        style={design.item}
        mark={design.mark}
        selected={selected}
        number={number}
        lead={lead}
        showKind={showKind}
        onOpen={() => onOpen?.()}
        body={
          inline.length === 0 ? undefined : (
            <PassageBody detail={detail} fields={inline.map((b) => b.field)} />
          )
        }
        digest={digest}
      />
    </RefHandlerProvider>
  );
}
