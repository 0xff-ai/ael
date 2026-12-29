// The docked `.ael` spec pane: lives beside Overview, Document, System map, and Health check,
// following the currently selected entity to its `.ael/*.k` declaration while letting the reader
// browse any `.ael/` file in the workspace. On System map with a node selected, offers a unified
// `Summary | .ael` switch so there are never two competing right-hand sidebars.
import { Select } from '@base-ui/react/select';
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { ArrowSquareOutIcon, CaretDownIcon, CrosshairIcon, XIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { Link, useNavigate, useSearch } from '@tanstack/react-router';
import { clsx } from 'clsx';
import type { ReactNode } from 'react';
import { useEffect, useMemo, useState } from 'react';
import { fullSourceQuery, snapshotFilesQuery, staticDemo, useMapReport } from '../ael/api';
import type { Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { MapReport, ShowEntityDetail } from '../ael/schema';
import type { ShellSearch } from '../ael/search';
import { atDocument, carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { levelOf, openParam, project, systemView } from '../atlas/projection';
import { Glide, KindIcon, Note, RefHandlerProvider } from '../atoms';
import { GroundingCard } from '../document/Grounding';
import { SourceViewer } from '../document/SourceViewer';
import type { LineRange } from '../document/sourceModel';
import { lineHash } from '../document/sourceModel';
import { TONE } from '../reading/tone';
import { SEGMENT, SEGMENTS } from './controls';
import { EntitySummaryCard } from './EntitySummaryCard';

const SPEC_KEY = [
  { label: 'Intent', swatch: TONE.intent.bg },
  { label: 'Architecture', swatch: TONE.architecture.bg },
  { label: 'Behavior', swatch: TONE.behavior.bg },
  { label: 'Reasoning', swatch: TONE.reasoning.bg },
  { label: 'Forbids', swatch: 'bg-forbid' },
] as const;

type PaneMode = 'spec' | 'summary';

const LISTED_FIRST: readonly string[] = ['.ael/system.k', '.ael/kcl.mod'];

/** All `.ael/` spec files known to the workspace, with `.ael/system.k` first. */
function collectSpecFiles(
  graph: Graph,
  map: MapReport | undefined,
  snapshotFiles: readonly string[] | undefined,
): string[] {
  const files = new Set<string>();
  const systemFile = map?.context?.system?.loc?.file;
  if (systemFile !== undefined && systemFile !== '') {
    files.add(systemFile);
  }
  for (const term of map?.context?.terms ?? []) {
    const file = term.loc?.file;
    if (file !== undefined && file !== '') {
      files.add(file);
    }
  }
  for (const detail of graph.all) {
    const file = detail.entity.loc?.file;
    if (file !== undefined && file !== '') {
      files.add(file);
    }
  }
  for (const file of snapshotFiles ?? []) {
    if (file.startsWith('.ael/') && (file.endsWith('.k') || file === '.ael/kcl.mod')) {
      files.add(file);
    }
  }
  const others = [...files].filter((file) => !LISTED_FIRST.includes(file));
  return [
    ...LISTED_FIRST.filter((file) => files.has(file)),
    ...others.sort((a, b) => a.localeCompare(b)),
  ];
}

/** 1-based closing line of the KCL block opening at `startLine` (1-based). */
function blockEnd(lines: readonly string[], startLine: number): number {
  const start = startLine - 1;
  if (start < 0 || start >= lines.length) {
    return startLine;
  }
  let depth = 0;
  let opened = false;
  for (let i = start; i < lines.length; i++) {
    const line = lines[i] ?? '';
    let quote = false;
    for (let column = 0; column < line.length; column++) {
      const ch = line[column];
      if (quote) {
        if (ch === '\\') {
          column++;
        } else if (ch === '"') {
          quote = false;
        }
      } else if (ch === '"') {
        quote = true;
      } else if (ch === '#') {
        break;
      } else if (ch === '{') {
        depth++;
        opened = true;
      } else if (ch === '}') {
        depth--;
      }
    }
    if (opened && depth <= 0) {
      return i + 1;
    }
    if (!opened && i > start) {
      return startLine;
    }
  }
  return Math.min(lines.length, startLine + 24);
}

/** The declaration that starts at `line`, or that line alone until the source has loaded. */
function declarationRange(line: number, source: readonly string[] | undefined): LineRange {
  return { start: line, end: source === undefined ? line : blockEnd(source, line) };
}

export function SpecPane({
  ws,
  graph,
  current,
  mapView,
  documentView = false,
  fullPage = false,
  onClose,
}: {
  ws: string;
  graph: Graph;
  /** Currently focused entity across Document, System map, `.ael`, or Entity page. */
  current?: string;
  /** On System map, show a unified `.ael | Summary` switch when an entity is selected. */
  mapView: boolean;
  /** On Document, show a unified `.ael | Grounding` switch when an entity is selected. */
  documentView?: boolean;
  /** Full-page `.ael` perspective: hides pop-out and close buttons. */
  fullPage?: boolean;
  onClose: () => void;
}) {
  const map = useMapReport(ws);
  const snapshotFiles = useQuery({ ...snapshotFilesQuery(ws), enabled: staticDemo }).data;
  const specFiles = useMemo(
    () => collectSpecFiles(graph, map, snapshotFiles),
    [graph, map, snapshotFiles],
  );
  const detail = current === undefined ? undefined : graph.get(current);
  const currentLoc = detail?.entity.loc;

  const [mode, setMode] = useState<PaneMode>('spec');
  const [pinnedFile, setPinnedFile] = useState<string>();
  const [manualRange, setManualRange] = useState<LineRange | null>(null);

  // Clicking/selecting a new entity snaps the `.ael` pane directly to its declaration.
  useEffect(() => {
    void current;
    setPinnedFile(undefined);
    setManualRange(null);
  }, [current]);

  const showSecondaryToggle = !fullPage && (mapView || documentView) && detail !== undefined;
  const secondaryLabel = documentView ? 'Grounding' : 'Summary';
  const activeMode: PaneMode = showSecondaryToggle ? mode : 'spec';
  const activeFile = pinnedFile ?? currentLoc?.file ?? specFiles[0];
  const following = pinnedFile === undefined || pinnedFile === currentLoc?.file;

  const sourceData = useQuery({
    ...fullSourceQuery(ws, activeFile ?? ''),
    enabled: activeFile !== undefined,
  }).data;

  const autoRange =
    following && currentLoc !== undefined && activeFile === currentLoc.file
      ? declarationRange(currentLoc.line, sourceData?.lines)
      : null;

  const activeRange = manualRange ?? autoRange;
  const displayTitle = detail === undefined ? undefined : titleOf(detail.entity).text;

  let paneContent: ReactNode;
  if (activeMode === 'summary' && detail !== undefined) {
    paneContent = (
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3">
        {documentView ? (
          <DocumentGrounding ws={ws} detail={detail} />
        ) : (
          <EntitySummary
            ws={ws}
            graph={graph}
            entity={keyOf(detail.entity.key)}
            onShowSpec={() => setMode('spec')}
          />
        )}
      </div>
    );
  } else if (activeFile === undefined) {
    paneContent = (
      <div className="p-5">
        <Note>No .ael spec files in this workspace.</Note>
      </div>
    );
  } else {
    paneContent = (
      <>
        <SourceViewer
          ws={ws}
          file={activeFile}
          range={activeRange}
          onRange={setManualRange}
          embedded
        />
        <section
          aria-label="Color key"
          className="flex shrink-0 flex-wrap items-center gap-x-3.5 gap-y-1 border-resting border-t bg-panel px-3 py-1.5"
        >
          {SPEC_KEY.map(({ label, swatch }) => (
            <span key={label} className="inline-flex items-center gap-1.5">
              <span aria-hidden className={clsx('size-[7px] shrink-0', swatch)} />
              <span className="t-note text-secondary">{label}</span>
            </span>
          ))}
        </section>
      </>
    );
  }

  const body = (
    <>
      <header className="flex h-9 shrink-0 items-center gap-2 border-resting border-b bg-panel px-2.5">
        {showSecondaryToggle && (
          <ToggleGroup
            aria-label="Pane view"
            value={[activeMode]}
            onValueChange={(value) => {
              const next = value[0];
              if (next === 'spec' || next === 'summary') {
                setMode(next);
              }
            }}
            className={clsx(SEGMENTS, 'shrink-0')}
          >
            <Toggle value="spec" className={SEGMENT}>
              .ael
            </Toggle>
            <Toggle value="summary" className={SEGMENT}>
              {secondaryLabel}
            </Toggle>
          </ToggleGroup>
        )}
        {activeMode === 'spec' && activeFile !== undefined && (
          <SpecFilePicker
            files={specFiles}
            value={activeFile}
            onChange={(next) => {
              setPinnedFile(next);
              setManualRange(null);
            }}
          />
        )}
        {fullPage && activeMode === 'spec' && detail !== undefined && following && (
          <span className="hidden min-w-0 items-center gap-1.5 border-resting border-l pl-2 sm:inline-flex">
            <KindIcon kind={detail.entity.key.kind} size={14} className="shrink-0" />
            <span className="t-label truncate text-secondary">{displayTitle}</span>
          </span>
        )}
        {activeMode === 'summary' && displayTitle !== undefined && (
          <span className="t-strong min-w-0 truncate">{displayTitle}</span>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {activeMode === 'spec' && !following && currentLoc !== undefined && (
            <button
              type="button"
              onClick={() => {
                setPinnedFile(undefined);
                setManualRange(null);
              }}
              title={`Jump to ${displayTitle ?? current}`}
              className="t-note inline-flex h-6 items-center gap-1 border border-resting bg-raised px-1.5 text-ink transition-transform duration-100 ease-out hover:bg-selection active:scale-[0.97]"
            >
              <CrosshairIcon size={12} aria-hidden />
              Follow
            </button>
          )}
          {!fullPage && activeMode === 'spec' && activeFile !== undefined && (
            <Link
              to="/w/$ws/file/$"
              params={{ ws, _splat: activeFile }}
              search={(prev: unknown) => ({
                ...carried(shellSearch.parse(prev)),
                tab: 'source' as const,
              })}
              hash={activeRange === null ? undefined : lineHash(activeRange)}
              aria-label={`Open ${activeFile} full screen`}
              title="Open file full screen"
              className="touch-hit flex size-6 items-center justify-center text-secondary transition-transform duration-100 ease-out hover:text-ink active:scale-[0.97]"
            >
              <ArrowSquareOutIcon size={14} aria-hidden />
            </Link>
          )}
          {!fullPage && (
            <button
              type="button"
              aria-label="Close .ael pane"
              title="Close .ael pane (\)"
              onClick={onClose}
              className="touch-hit flex size-6 items-center justify-center text-secondary transition-transform duration-100 ease-out hover:text-ink active:scale-[0.97]"
            >
              <XIcon size={14} aria-hidden />
            </button>
          )}
        </div>
      </header>
      {paneContent}
    </>
  );

  if (fullPage) {
    return (
      <div data-testid="spec-pane" className="flex h-full min-h-0 flex-1 flex-col bg-ground">
        {body}
      </div>
    );
  }
  return (
    <aside
      aria-label=".ael spec"
      data-testid="spec-pane"
      className="flex h-full min-h-0 flex-1 flex-col bg-ground"
    >
      {body}
    </aside>
  );
}

function SpecFilePicker({
  files,
  value,
  onChange,
}: {
  files: readonly string[];
  value: string;
  onChange: (next: string) => void;
}) {
  if (files.length <= 1) {
    return <span className="t-mono-s min-w-0 truncate text-ink">{value}</span>;
  }
  return (
    <Select.Root
      value={value}
      items={files.map((file) => ({ value: file, label: file }))}
      onValueChange={(next) => {
        if (next !== null && next !== value) {
          onChange(next);
        }
      }}
    >
      <Select.Trigger
        aria-label="Spec file"
        title={value}
        className="flex h-7 min-w-0 max-w-full items-center gap-1 px-1.5 text-ink transition-transform duration-100 ease-out hover:bg-selection active:scale-[0.98]"
      >
        <Select.Value className="t-mono-s truncate text-ink" />
        <Select.Icon className="shrink-0 text-secondary">
          <CaretDownIcon size={11} aria-hidden />
        </Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner
          side="bottom"
          align="start"
          sideOffset={6}
          alignItemWithTrigger={false}
          className="z-50"
        >
          <Select.Popup className="surface-popup motion-popup max-h-[320px] min-w-[220px] overflow-y-auto overscroll-contain py-1">
            <Glide source="highlighted" fill="bg-selection">
              <Select.List>
                {files.map((file) => (
                  <Select.Item
                    key={file}
                    value={file}
                    className="t-mono-s flex h-7 cursor-default items-center px-3 text-ink data-selected:font-medium pointer-coarse:h-10"
                  >
                    <Select.ItemText>{file}</Select.ItemText>
                  </Select.Item>
                ))}
              </Select.List>
            </Glide>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

function DocumentGrounding({ ws, detail }: { ws: string; detail: ShowEntityDetail }) {
  const navigate = useNavigate();
  return (
    <RefHandlerProvider
      value={{
        open: (key) => {
          void navigate({
            to: '/w/$ws',
            params: { ws },
            search: (prev: unknown) => atDocument(shellSearch.parse(prev), key),
            resetScroll: false,
          });
          return true;
        },
        peek: false,
      }}
    >
      <GroundingCard key={keyOf(detail.entity.key)} detail={detail} pinned />
    </RefHandlerProvider>
  );
}

function EntitySummary({
  ws,
  graph,
  entity,
  onShowSpec,
}: {
  ws: string;
  graph: Graph;
  entity: string;
  onShowSpec: () => void;
}) {
  const navigate = useNavigate();
  const scope = useSearch({ strict: false, select: (s) => (s as Partial<ShellSearch>).scope });
  const open = useSearch({ strict: false, select: (s) => (s as Partial<ShellSearch>).open });
  const ports = useSearch({ strict: false, select: (s) => (s as Partial<ShellSearch>).ports });
  const view = useMemo(() => systemView(graph, open, ports), [graph, open, ports]);
  const projection = useMemo(
    () => project(graph, levelOf(graph, scope), view),
    [graph, scope, view],
  );
  return (
    <EntitySummaryCard
      ws={ws}
      graph={graph}
      entity={entity}
      projection={projection}
      onShowSpec={onShowSpec}
      onToggle={(container, nextOpen) => {
        const next = new Set(view.open);
        if (nextOpen) {
          next.add(container);
        } else {
          next.delete(container);
        }
        void navigate({
          to: '.',
          search: (prev: unknown) => ({
            ...shellSearch.parse(prev),
            open: openParam(graph, next),
          }),
          replace: false,
          resetScroll: false,
        });
      }}
      onDrill={(component) =>
        void navigate({
          to: '.',
          search: (prev: unknown) => ({ ...shellSearch.parse(prev), scope: component }),
          replace: false,
          resetScroll: false,
        })
      }
    />
  );
}
