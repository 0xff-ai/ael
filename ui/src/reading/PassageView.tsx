// A passage gathers single values into fact lines. References expand in place below it.
import type { ReactNode } from 'react';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { Diagnostic, ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';
import { RefHandlerProvider } from '../atoms';
import type { Density } from '../document/fields';
import type { ItemStyle } from './DocItem';
import { DocItem } from './DocItem';
import { Facts, FieldView, isFact } from './FieldView';
import { FindingsButton } from './FindingsButton';
import { RelationLines, useExpanding } from './Inline';
import type { FieldId } from './passage';
import { passage } from './passage';

export interface PassageProps {
  detail: ShowEntityDetail;
  graph: Graph;
  density: Density;
  item: ItemStyle;
  findings: readonly Diagnostic[];
  selected: boolean;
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
  for (const field of fields) {
    const last = runs.at(-1);
    if (isFact(detail, field)) {
      if (Array.isArray(last)) {
        last.push(field);
      } else {
        runs.push([field]);
      }
    } else {
      runs.push(field);
    }
  }
  return (
    <>
      {runs.map(
        (run): ReactNode =>
          Array.isArray(run) ? (
            <Facts key={run.join()} detail={detail} fields={run} />
          ) : (
            <div key={run} data-field={run}>
              <FieldView detail={detail} field={run} />
            </div>
          ),
      )}
    </>
  );
}

export function Passage({
  detail,
  graph,
  density,
  item,
  findings,
  selected,
  lead,
  showKind,
  onOpen,
  incoming = true,
}: PassageProps) {
  const { inline, folded } = passage(detail, density);
  const key = keyOf(detail.entity.key);
  const expanding = useExpanding(graph, [key], incoming);
  // The verdict stays in sight; the relations read as quiet lines below.
  const groups = folded.flatMap((f) => f.groups).filter((g) => incoming || g.dir === 'out');
  const digest =
    findings.length === 0 && groups.length === 0 && expanding.opened === null ? undefined : (
      <div className="flex flex-col gap-1.5">
        {findings.length > 0 && (
          <FindingsButton
            findings={findings}
            label={`Findings on ${titleOf(detail.entity).text}`}
            onOpen={() => onOpen?.('health')}
          />
        )}
        <RelationLines groups={groups} />
        {expanding.opened}
      </div>
    );
  return (
    <RefHandlerProvider value={expanding.handler}>
      <DocItem
        detail={detail}
        style={item}
        selected={selected}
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
