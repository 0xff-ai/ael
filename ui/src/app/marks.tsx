// The marks every subject can switch on (`?marks=health,diff,locked`): which entities the check
// names, which the diff changes, which have locked anchors. They annotate what is on
// screen (rail glyphs, minimap tint, a line under an entity's heading) and never filter it. A
// mark that is off, or whose report has not loaded, marks nothing.
import { useQuery } from '@tanstack/react-query';
import { createContext, use, useMemo } from 'react';
import { anchorsQuery, diffQuery, staticDemo, useCheckReport } from '../ael/api';
import { anchoredKeys, type Graph } from '../ael/graph';
import { keyOf } from '../ael/keys';
import { DIFF_LETTER, type DiffMark, type MarkData, marksOn } from '../ael/marks';
import type { AnchorLockKind, CheckReport, ContextEnvelope, DiffReport } from '../ael/schema';
import { marksOf, type ShellSearch } from '../ael/search';

export { DIFF_LETTER, type DiffMark, type MarkData, marksOn };

const NONE: MarkData = { on: new Set() };
const MarksContext = createContext<MarkData>(NONE);
export const MarksProvider = MarksContext.Provider;
export const useMarks = (): MarkData => use(MarksContext);

function healthMarks(check: CheckReport): Map<string, number> {
  const out = new Map<string, number>();
  for (const d of check.diagnostics) {
    if (d.entity === null) continue;
    const key = keyOf(d.entity);
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

function diffMarks(diff: DiffReport): Map<string, DiffMark> {
  return new Map(
    diff.changes.map((c) => [keyOf(c.key), c.change === 'renamed_entity' ? 'renamed' : c.change]),
  );
}

function lockedMarks(
  anchors: Pick<ContextEnvelope, 'resolved_anchors'>,
): Map<string, Set<AnchorLockKind>> {
  const out = new Map<string, Set<AnchorLockKind>>();
  for (const a of anchors.resolved_anchors) {
    if (a.locked === undefined) continue;
    const key = keyOf(a.entity);
    const kinds = out.get(key) ?? new Set();
    kinds.add(a.locked);
    out.set(key, kinds);
  }
  return out;
}

export function useMarkData(ws: string, graph: Graph, search: ShellSearch): MarkData {
  const on = marksOf(search);
  const check = useCheckReport(ws);
  const diff = useQuery({ ...diffQuery(ws), enabled: !staticDemo && on.has('diff') }).data;
  const keys = useMemo(() => anchoredKeys(graph), [graph]);
  const anchors = useQuery({ ...anchorsQuery(ws, keys), enabled: on.has('locked') }).data;
  const health = useMemo(() => (check === undefined ? undefined : healthMarks(check)), [check]);
  const changed = useMemo(() => (diff === undefined ? undefined : diffMarks(diff)), [diff]);
  const locked = useMemo(
    () => (anchors === undefined ? undefined : lockedMarks({ resolved_anchors: anchors.resolved })),
    [anchors],
  );
  const marks = search.marks;
  // biome-ignore lint/correctness/useExhaustiveDependencies: `on` is derived from `marks`
  return useMemo(
    () => ({
      on,
      health: on.has('health') ? health : undefined,
      diff: on.has('diff') ? changed : undefined,
      locked: on.has('locked') ? locked : undefined,
    }),
    [marks, health, changed, locked],
  );
}
