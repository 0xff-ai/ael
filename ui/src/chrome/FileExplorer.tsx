// The Explorer's File grouping: the workspace's files as a @pierre/trees tree (flattened empty
// directories, a filter that hides what does not match, Git status in its lane), skinned to the
// theme by `theme/trees.css`. A file opens its page (`/w/$ws/file/<path>`), and the file the
// reader is on is the selected row. Facet and Component keep the entity tree.
import type { FileTree as FileTreeModel, GitStatusEntry } from '@pierre/trees';
import { FileTree, useFileTree } from '@pierre/trees/react';
import { useNavigate } from '@tanstack/react-router';
import { useEffect, useLayoutEffect, useMemo, useRef } from 'react';
import { useCheckReport } from '../ael/api';
import type { Graph } from '../ael/graph';
import type { MarkData } from '../ael/marks';
import { carried, shellSearch } from '../ael/search';
import { ErrorMessage } from '../atoms';
import { useCoarse } from '../theme/media';
import { ancestorsOf, fileStatuses, findingsByFile } from './filePaths';
import { useWorkspaceFiles } from './useWorkspaceFiles';

/** The hazard mark, as a sprite the tree's decoration lane can draw (theme `HazardSwatch`). */
const SPRITES = `<svg xmlns="http://www.w3.org/2000/svg" style="display:none"><symbol id="ael-hazard" viewBox="0 0 12 12"><defs><clipPath id="ael-hazard-box"><rect width="12" height="12"/></clipPath></defs><g clip-path="url(#ael-hazard-box)" stroke="currentColor" stroke-width="2.83"><path d="M-2 2 2 -2M-2 10 10 -2M2 14 14 2M10 14 14 10"/></g></symbol></svg>`;

/** What variables cannot reach: square scrollbar thumbs, hairline guides that stay. */
const UNSAFE_CSS = `
[data-file-tree-virtualized-scroll="true"]::-webkit-scrollbar-thumb { border-radius: 0; }
[data-item-section="spacing-item"] { opacity: 1; }
:host(:hover) [data-item-section="spacing-item"] { opacity: 1; }
[data-type="item"][data-item-selected="true"] { font-weight: 500; }
[data-file-tree-search-container] { padding-inline: 6px; margin-block: 2px 6px; }
[data-file-tree-search-input] { border-radius: 0; font-weight: 400; }
[data-item-section="decoration"] { color: var(--trees-fg); }
`;

interface FileExplorerProps {
  ws: string;
  graph: Graph;
  /** The file the reader is on. */
  current?: string;
  marks: MarkData;
  /** A file was opened; the drawer closes on it. */
  onFollow?: () => void;
}

export function FileExplorer({ ws, graph, current, marks, onFollow }: FileExplorerProps) {
  const { files: paths, anchors, errors } = useWorkspaceFiles(ws, graph);
  const check = useCheckReport(ws);
  const statuses = useMemo(
    () => fileStatuses(paths ?? [], anchors ?? [], graph.all, marks.diff),
    [paths, anchors, graph, marks.diff],
  );
  const findings = useMemo(
    () =>
      marks.health === undefined || check === undefined
        ? new Map<string, number>()
        : findingsByFile(check.diagnostics),
    [marks.health, check],
  );
  return (
    <nav
      aria-label="Files"
      className="flex min-h-0 flex-1 flex-col border-resting border-t pt-1.5"
      data-testid="file-explorer"
    >
      {errors.length > 0 && (
        <div role="alert" className="flex flex-col gap-1 border-resting border-b px-3 pb-2">
          <p className="t-note">Could not load some workspace files.</p>
          {errors.map((err, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: parallel query errors have no stable id
            <ErrorMessage key={i} error={err} />
          ))}
        </div>
      )}
      {paths !== undefined && (
        <Tree
          key={ws}
          ws={ws}
          paths={paths}
          statuses={statuses}
          findings={findings}
          current={current}
          onFollow={onFollow}
        />
      )}
    </nav>
  );
}

interface TreeProps {
  ws: string;
  paths: readonly string[];
  statuses: readonly GitStatusEntry[];
  findings: ReadonlyMap<string, number>;
  current?: string;
  onFollow?: () => void;
}

function Tree({ ws, paths, statuses, findings, current, onFollow }: TreeProps) {
  const navigate = useNavigate();
  const coarse = useCoarse();
  // The model is made once: what it calls back reads the latest props through refs.
  const latest = useRef({ ws, current, onFollow, findings, navigate });
  useLayoutEffect(() => {
    latest.current = { ws, current, onFollow, findings, navigate };
  });
  /** Set while the selection follows the route, so it does not navigate again. */
  const syncing = useRef(false);
  const { model } = useFileTree({
    paths,
    flattenEmptyDirectories: true,
    initialExpandedPaths: current === undefined ? [] : ancestorsOf(current),
    initialSelectedPaths: current === undefined ? [] : [current],
    search: true,
    fileTreeSearchMode: 'hide-non-matches',
    searchBlurBehavior: 'retain',
    itemHeight: coarse ? 40 : 24,
    overscan: 12,
    icons: { set: 'minimal', colored: false, spriteSheet: SPRITES },
    labels: { searchPlaceholder: 'Filter files' },
    gitStatus: statuses,
    unsafeCSS: UNSAFE_CSS,
    renderRowDecoration: ({ item }) => {
      const count = latest.current.findings.get(item.path);
      if (count === undefined || item.kind !== 'file') {
        return null;
      }
      return { icon: 'ael-hazard', title: count === 1 ? '1 finding' : `${count} findings` };
    },
    onSelectionChange: (selected) => {
      if (syncing.current) {
        return;
      }
      const path = selected.length === 1 ? selected[0] : undefined;
      const {
        ws: latestWs,
        current: latestCurrent,
        onFollow: latestOnFollow,
        navigate: latestNavigate,
      } = latest.current;
      if (
        path === undefined ||
        path === latestCurrent ||
        model.getItem(path)?.isDirectory() !== false
      ) {
        return;
      }
      latestOnFollow?.();
      void latestNavigate({
        to: '/w/$ws/file/$',
        params: { ws: latestWs, _splat: path },
        search: (prev) => carried(shellSearch.parse(prev)),
      });
    },
  });

  // New files (the scan landing) reset the rows; the current file's folders open again.
  const first = useRef(paths);
  useEffect(() => {
    if (first.current === paths) {
      return;
    }
    first.current = paths;
    const query = model.isSearchOpen() ? model.getSearchValue() : '';
    model.resetPaths(paths, {
      initialExpandedPaths: current === undefined ? [] : ancestorsOf(current),
    });
    // A filter typed before the reset filters the new rows too. Setting the same value again is
    // a no-op in the model, so it is cleared first (the search stays open).
    if (query !== '') {
      model.setSearch('');
      model.setSearch(query);
    }
  }, [model, paths, current]);
  useEffect(() => {
    model.setGitStatus(statuses);
  }, [model, statuses]);
  // The decorations read `findings` when rows render: re-render them when it changes.
  useEffect(() => {
    void findings;
    model.setIcons({ set: 'minimal', colored: false, spriteSheet: SPRITES });
  }, [model, findings]);
  // After a reset too: the rows it made are the ones to select.
  useEffect(() => {
    void paths;
    follow(model, current, syncing);
  }, [model, current, paths]);

  return <FileTree model={model} className="ael-file-tree" />;
}

/** The selection follows the route: the current file alone, its folders open, scrolled to. */
function follow(model: FileTreeModel, current: string | undefined, syncing: { current: boolean }) {
  syncing.current = true;
  try {
    for (const path of model.getSelectedPaths()) {
      if (path !== current) {
        model.getItem(path)?.deselect();
      }
    }
    if (current === undefined) {
      return;
    }
    const item = model.getItem(current);
    if (item === null || item.isDirectory()) {
      return;
    }
    for (const dir of ancestorsOf(current)) {
      const folder = model.getItem(dir) ?? model.getItem(`${dir}/`);
      if (folder !== null && 'expand' in folder && !folder.isExpanded()) {
        folder.expand();
      }
    }
    if (!item.isSelected()) {
      item.select();
    }
    model.scrollToPath(current, { focus: false, offset: 'nearest' });
  } finally {
    syncing.current = false;
  }
}
