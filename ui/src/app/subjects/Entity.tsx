// `/w/$ws/e/$key`: one entity in full at the page's width, under a bar with its place in the document
// and its neighbours. `?view=context` is its agent context instead (`ael inspect <key>`).
import { useGraph } from '../../ael/api';
import { workspaceLabel } from '../../ael/github';
import { keyOf } from '../../ael/keys';
import type { ShellSearch } from '../../ael/search';
import { titleOf } from '../../ael/title';
import { DEFAULT_ORDER } from '../../reading/order';
import { Document, DocumentRow } from '../document';
import { DocumentMessage } from '../states';
import { ContextPanel } from './Context';
import { EntityBar } from './EntityBar';
import { EntityView } from './EntityView';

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
    <Document
      label={titleOf(detail.entity).text}
      bar={
        context ? undefined : (
          <EntityBar ws={ws} detail={detail} order={search.order ?? DEFAULT_ORDER} />
        )
      }
    >
      {context ? (
        <DocumentRow
          main={<ContextPanel ws={ws} entityKey={entityKey} search={search} key={entityKey} />}
        />
      ) : (
        // A page of its own: what the reader unfolded on the last one stays there.
        <div className="pt-5 pb-12">
          <DocumentRow
            main={
              <div key={entityKey} data-entity-key={keyOf(detail.entity.key)}>
                <EntityView ws={ws} detail={detail} />
              </div>
            }
          />
        </div>
      )}
    </Document>
  );
}
