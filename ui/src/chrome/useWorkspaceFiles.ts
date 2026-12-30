import { useQuery } from '@tanstack/react-query';
import { useMemo } from 'react';
import { anchorsQuery, scanQuery, snapshotFilesQuery, staticDemo } from '../ael/api';
import type { Graph } from '../ael/graph';
import { anchoredKeys } from '../ael/graph';
import { workspaceFiles } from './filePaths';

/** Workspace file paths, resolved anchors, and any fetch errors, shared by FileExplorer and Jump. */
export function useWorkspaceFiles(ws: string, graph: Graph) {
  const snapshot = useQuery({ ...snapshotFilesQuery(ws), enabled: staticDemo });
  const scan = useQuery({ ...scanQuery(ws), enabled: !staticDemo });
  const keys = useMemo(() => anchoredKeys(graph), [graph]);
  const anchors = useQuery({ ...anchorsQuery(ws, keys), enabled: keys.length > 0 });
  const files = useMemo(
    () =>
      staticDemo
        ? snapshot.data
        : workspaceFiles(
            graph.all,
            scan.data,
            anchors.data?.resolved.map((a) => a.file),
          ),
    [snapshot.data, graph, scan.data, anchors.data],
  );
  const errors = [staticDemo ? snapshot.error : scan.error, anchors.error].filter(
    (e) => e !== null,
  );
  return { files, anchors: anchors.data?.resolved, errors };
}
