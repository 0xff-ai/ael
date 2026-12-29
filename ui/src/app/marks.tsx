// The marks every subject can switch on (`?marks=health,diff,pinned`): which entities the check
// names, which the diff changes, which have pinned anchors. They annotate what is on
// screen (rail glyphs, minimap tint, a line under an entity's heading) and never filter it. A
// mark that is off, or whose report has not loaded, marks nothing.
import { useQuery } from '@tanstack/react-query';
import { createContext, use, useMemo } from 'react';
import { anchorsQuery, diffQuery, staticDemo, useCheckReport } from '../ael/api';
import type { Graph } from '../ael/graph';
import { anchoredKeys } from '../ael/graph';
import { keyOf } from '../ael/keys';
import type { DiffMark, MarkData } from '../ael/marks';
import type { AnchorPinKind, CheckReport, ContextEnvelope, DiffReport } from '../ael/schema';
import type { ShellSearch } from '../ael/search';
import { marksOf } from '../ael/search';

export type { MarkData };

const NONE: MarkData = { on: new Set() };
const MarksContext = createContext<MarkData>(NONE);
export const MarksProvider = MarksContext.Provider;
export const useMarks = (): MarkData => use(MarksContext);

function healthMarks(check: CheckReport): Map<string, number> {
  const out = new Map<string, number>();
  for (const diagnostic of check.diagnostics) {
    if (diagnostic.entity === null) {
      continue;
    }
    const key = keyOf(diagnostic.entity);
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

function diffMarks(diff: DiffReport): Map<string, DiffMark> {
  return new Map(
    diff.changes.map((c) => [keyOf(c.key), c.change === 'renamed_entity' ? 'renamed' : c.change]),
  );
}

function pinnedMarks(
  anchors: Pick<ContextEnvelope, 'resolved_anchors'>,
): Map<string, Set<AnchorPinKind>> {
  const out = new Map<string, Set<AnchorPinKind>>();
  for (const resolvedAnchor of anchors.resolved_anchors) {
    if (resolvedAnchor.pinned === undefined) {
      continue;
    }
    const key = keyOf(resolvedAnchor.entity);
    const kinds = out.get(key) ?? new Set();
    kinds.add(resolvedAnchor.pinned);
    out.set(key, kinds);
  }
  return out;
}

export function useMarkData(ws: string, graph: Graph, search: ShellSearch): MarkData {
  const { marks } = search;
  const on = useMemo(() => marksOf({ marks }), [marks]);
  const check = useCheckReport(ws);
  const diff = useQuery({ ...diffQuery(ws), enabled: !staticDemo && on.has('diff') }).data;
  const keys = useMemo(() => anchoredKeys(graph), [graph]);
  const anchors = useQuery({ ...anchorsQuery(ws, keys), enabled: on.has('pinned') }).data;
  const health = useMemo(() => (check === undefined ? undefined : healthMarks(check)), [check]);
  const changed = useMemo(() => (diff === undefined ? undefined : diffMarks(diff)), [diff]);
  const pinned = useMemo(
    () => (anchors === undefined ? undefined : pinnedMarks({ resolved_anchors: anchors.resolved })),
    [anchors],
  );
  return useMemo(
    () => ({
      on,
      health: on.has('health') ? health : undefined,
      diff: on.has('diff') ? changed : undefined,
      pinned: on.has('pinned') ? pinned : undefined,
    }),
    [on, health, changed, pinned],
  );
}
