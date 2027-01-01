// The docked pane beside a view, following the selected entity. On the Document and the System map it
// shows the entity in full; elsewhere, or with nothing selected, an `.ael/*.k` file at the entity's
// declaration, and any other `.ael/` file the reader picks.
import { Select } from '@base-ui/react/select';
import {
  ArrowSquareOutIcon,
  ArrowsOutSimpleIcon,
  CaretDownIcon,
  CrosshairIcon,
  PushPinIcon,
  XIcon,
} from '@phosphor-icons/react';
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
import { carried, shellSearch } from '../ael/search';
import { titleOf } from '../ael/title';
import { levelOf, nodesByKey, project, systemView, toggleParam } from '../atlas/projection';
import { Glide, KindIcon, Note } from '../atoms';
import { SourceViewer } from '../document/SourceViewer';
import type { LineRange } from '../document/sourceModel';
import { declarationRange, lineHash } from '../document/sourceModel';
import { TONE } from '../reading/tone';
import { EntityActions } from './EntitySummaryCard';

const SPEC_KEY = [
  { label: 'Intent', swatch: TONE.intent.bg },
  { label: 'Architecture', swatch: TONE.architecture.bg },
  { label: 'Behavior', swatch: TONE.behavior.bg },
  { label: 'Reasoning', swatch: TONE.reasoning.bg },
  { label: 'Forbids', swatch: 'bg-forbid' },
] as const;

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

export function SpecPane({
  ws,
  graph,
  current,
  mapView,
  inspect,
  fullPage = false,
  pin,
  onClose,
}: {
  ws: string;
  graph: Graph;
  /** Currently focused entity across Document, System map, `.ael`, or Entity page. */
  current?: string;
  /** The entity view offers the map's own actions. */
  mapView: boolean;
  /**
   * Renders the selected entity in full, `actions` over it. Absent: the pane shows source only.
   */
  inspect?: (detail: ShowEntityDetail, actions: ReactNode) => ReactNode;
  /** Full-page `.ael` perspective: hides pop-out and close buttons. */
  fullPage?: boolean;
  /** Where the pane follows the reader: whether it is held on `current` instead. */
  pin?: { on: boolean; toggle: () => void };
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

  const [pinnedFile, setPinnedFile] = useState<string>();
  const [manualRange, setManualRange] = useState<LineRange | null>(null);

  // Clicking/selecting a new entity snaps the `.ael` pane directly to its declaration.
  useEffect(() => {
    void current;
    setPinnedFile(undefined);
    setManualRange(null);
  }, [current]);

  const inspects = !fullPage && inspect !== undefined && detail !== undefined;
  const activeFile = pinnedFile ?? currentLoc?.file ?? specFiles[0];
  const following = pinnedFile === undefined || pinnedFile === currentLoc?.file;

  const sourceData = useQuery({
    ...fullSourceQuery(ws, activeFile ?? ''),
    enabled: !inspects && activeFile !== undefined,
  }).data;

  const autoRange =
    following && currentLoc !== undefined && activeFile === currentLoc.file
      ? declarationRange(currentLoc.line, sourceData?.lines)
      : null;

  const activeRange = manualRange ?? autoRange;
  const displayTitle = detail === undefined ? undefined : titleOf(detail.entity).text;

  let paneContent: ReactNode;
  if (inspects) {
    paneContent = inspect(
      detail,
      mapView ? <MapActions ws={ws} graph={graph} entity={keyOf(detail.entity.key)} /> : undefined,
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
        {!inspects && activeFile !== undefined && (
          <SpecFilePicker
            files={specFiles}
            value={activeFile}
            onChange={(next) => {
              setPinnedFile(next);
              setManualRange(null);
            }}
          />
        )}
        {fullPage && detail !== undefined && following && (
          <span className="hidden min-w-0 items-center gap-1.5 border-resting border-l pl-2 sm:inline-flex">
            <KindIcon kind={detail.entity.key.kind} size={14} className="shrink-0" />
            <span className="t-label truncate text-secondary">{displayTitle}</span>
          </span>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {!inspects && !following && currentLoc !== undefined && (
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
          {!fullPage && !inspects && activeFile !== undefined && (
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
          {inspects && (
            <Link
              to="/w/$ws/e/$key"
              params={{ ws, key: keyOf(detail.entity.key) }}
              // The page is the same view at the page's width: nothing stands beside it.
              search={(prev: unknown) => ({ ...carried(shellSearch.parse(prev)), spec: false })}
              className="touch-hit t-label inline-flex h-6 items-center gap-1.5 px-1.5 text-secondary hover:bg-selection hover:text-ink"
            >
              <ArrowsOutSimpleIcon size={13} aria-hidden />
              Open page
            </Link>
          )}
          {pin !== undefined && detail !== undefined && (
            <button
              type="button"
              aria-pressed={pin.on}
              aria-label="Pin"
              title={pin.on ? 'Unpin' : 'Pin'}
              onClick={pin.toggle}
              className={clsx(
                'touch-hit flex size-6 items-center justify-center transition-transform duration-100 ease-out active:scale-[0.97]',
                pin.on ? 'bg-invert text-on-invert' : 'text-secondary hover:text-ink',
              )}
            >
              <PushPinIcon size={14} weight={pin.on ? 'fill' : 'regular'} aria-hidden />
            </button>
          )}
          {!fullPage && (
            <button
              type="button"
              aria-label="Close pane"
              title="Close pane (\)"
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
      <div
        data-testid="spec-pane"
        className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-ground"
      >
        {body}
      </div>
    );
  }
  return (
    <aside
      aria-label={inspects ? 'Entity' : '.ael spec'}
      data-testid="spec-pane"
      className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-ground"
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
          <Select.Popup className="surface-popup motion-popup min-w-[220px]">
            {/* The scroller stands inside: its fade is an animation the popup would wait for. */}
            <div className="max-h-[320px] overflow-y-auto overscroll-contain py-1">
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
            </div>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

/** What the map can do with the selected entity: open or close it there, draw its interior. */
function MapActions({ ws, graph, entity }: { ws: string; graph: Graph; entity: string }) {
  const navigate = useNavigate();
  const { scope, open, ports }: Partial<ShellSearch> = useSearch({ strict: false });
  const view = useMemo(() => systemView(graph, open, ports), [graph, open, ports]);
  const nodes = useMemo(
    () => nodesByKey(project(graph, levelOf(graph, scope), view).nodes),
    [graph, scope, view],
  );
  const go = (patch: Partial<ShellSearch>) =>
    void navigate({
      to: '.',
      search: (prev: unknown) => ({ ...shellSearch.parse(prev), ...patch }),
      resetScroll: false,
    });
  return (
    <EntityActions
      ws={ws}
      entity={entity}
      node={nodes.get(entity)}
      onToggle={(container, next) =>
        go({ open: toggleParam(graph, view.open, { container, open: next }) })
      }
      onDrill={(component) => go({ scope: component })}
    />
  );
}
