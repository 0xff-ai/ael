// `/w/$ws/file/<path>`: an existing file read two ways, its edit contract (`ael contract`) or its
// source, whole, with the architecture bound into it. A `#L` range in the URL opens the source
// at those lines; `tab` says which reading when the reader switched.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { useQuery } from '@tanstack/react-query';
import { useLocation, useNavigate } from '@tanstack/react-router';
import { clsx } from 'clsx';
import { contractQuery } from '../../ael/api';
import type { ShellSearch } from '../../ael/search';
import { ErrorMessage, Path } from '../../atoms';
import { SEGMENT, SEGMENTS } from '../../chrome/controls';
import { SourceViewer } from '../../document/SourceViewer';
import type { LineRange } from '../../document/sourceModel';
import { lineHash, parseLineHash } from '../../document/sourceModel';
import { EditContractView } from '../../review/EditContractView';
import { Document, DocumentRow, SubjectHeader, useShellLayout } from '../document';
import { oneColumn } from '../frame';
import { DelayedReading, DocumentMessage } from '../states';

type Tab = 'contract' | 'source';

const TAB_LABEL: Record<Tab, string> = { contract: 'Edit contract', source: 'Source' };
const TABS: readonly Tab[] = ['contract', 'source'];

/** The reading a file opens on: the one named, else source for `.ael/` spec files or `#L` ranges. */
const fileTab = (tab: Tab | undefined, range: LineRange | null, path: string): Tab =>
  tab ?? (range !== null || path.startsWith('.ael/') ? 'source' : 'contract');

export function FileSubject({
  ws,
  path,
  search,
}: {
  ws: string;
  path: string;
  search: ShellSearch;
}) {
  const contract = useQuery({ ...contractQuery(ws, path), enabled: path !== '' });
  const hash = useLocation({ select: (location) => location.hash });
  const navigate = useNavigate();
  const layout = useShellLayout();
  if (path === '') {
    return (
      <DocumentMessage>
        <p className="t-body">No file.</p>
      </DocumentMessage>
    );
  }
  const range = parseLineHash(hash);
  const item = contract.data?.items[0];
  const readable =
    item?.status === 'ok' && item.contract.exists && item.contract.kind !== 'directory';
  const tab = readable ? fileTab(search.tab, range, path) : 'contract';
  const choose = (next: Tab) =>
    void navigate({
      to: '.',
      // Leave the URL bare when the choice is what it would open on anyway.
      search: (prev: ShellSearch) => ({
        ...prev,
        tab: next === fileTab(undefined, range, path) ? undefined : next,
      }),
      hash: true,
      replace: true,
      resetScroll: false,
    });
  const pickLines = (next: LineRange) =>
    void navigate({
      to: '.',
      search: (prev: ShellSearch) => ({ ...prev, tab: undefined }),
      hash: lineHash(next),
      replace: true,
      resetScroll: false,
    });
  const header = (
    <SubjectHeader
      kicker={TAB_LABEL[tab]}
      title={<Path path={path} className="font-medium font-mono text-[22px] leading-[32px]" />}
    >
      {readable && (
        <ToggleGroup
          aria-label="Reading"
          value={[tab]}
          onValueChange={(value) => {
            const next = TABS.find((option) => option === value[0]);
            if (next !== undefined) {
              choose(next);
            }
          }}
          className={clsx(SEGMENTS, 'mt-2 self-start')}
        >
          {TABS.map((option) => (
            <Toggle key={option} value={option} className={SEGMENT}>
              {TAB_LABEL[option]}
            </Toggle>
          ))}
        </ToggleGroup>
      )}
    </SubjectHeader>
  );
  return (
    <Document label={TAB_LABEL[tab]}>
      <DocumentRow
        main={
          <div className="flex flex-col gap-6">
            {header}
            {contract.isPending && <DelayedReading />}
            {contract.isError && <ErrorMessage error={contract.error} />}
            {tab === 'contract' && contract.data && <EditContractView batch={contract.data} />}
          </div>
        }
      />
      {tab === 'source' && (
        // Wider than the text column: code reads at its own width, scrolling inside its pane.
        <div className={oneColumn(layout) ? 'px-5' : 'pr-6 pl-10'}>
          <SourceViewer ws={ws} file={path} range={range} onRange={pickLines} />
        </div>
      )}
    </Document>
  );
}
