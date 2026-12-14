// The document's closing chapters: one per pack, its records as a table beside the system they
// bind. Scoped to a component, a chapter keeps the records reaching it.
import { useState } from 'react';
import { useScope } from '../../atoms';
import { footprintAxis } from '../footprint';
import { type Pack, type PackRow, packsFor } from '../model';
import { Glyph, ownMark } from './Glyph';
import { useInspect } from './RecordDetail';
import { RecordTable } from './RecordTable';

function PackChapter({
  pack,
  rows,
  selected,
}: {
  pack: Pack;
  rows: readonly PackRow[];
  selected?: string;
}) {
  const { graph } = useScope();
  const inspect = useInspect();
  const [query, setQuery] = useState('');
  const [preset, setPreset] = useState<string>();
  const [group, setGroup] = useState<string>();
  const axis = footprintAxis(
    graph,
    rows.map((r) => r.footprint),
  );
  return (
    <section
      id={`pack-${pack.id}`}
      aria-label={`${pack.id} records`}
      data-pack-chapter={pack.id}
      className="flex min-w-0 flex-col gap-4 border-ink border-t pt-6"
    >
      <header className="flex flex-col gap-1">
        {/* Work wears its texture at the head of its chapter, as on its pack page. */}
        {ownMark(pack.ordinal) && <div aria-hidden className="work-band mb-2 h-2 w-24" />}
        <span className="t-caps text-secondary">Pack</span>
        <h2 className="t-subtitle flex items-center gap-2">
          <Glyph ordinal={pack.ordinal} size={13} />
          {pack.id}
        </h2>
      </header>
      <RecordTable
        pack={pack}
        rows={rows}
        query={query}
        onQuery={setQuery}
        views={pack.views}
        preset={preset}
        onPreset={setPreset}
        group={group}
        onGroup={setGroup}
        axis={axis}
        selected={selected}
        onInspect={inspect}
        storageKey={`chapter.${pack.id}`}
        label={`${pack.id} records`}
      />
    </section>
  );
}

export function PackChapters({ scope, selected }: { scope?: string; selected?: string }) {
  const { graph } = useScope();
  const packs = packsFor(graph);
  return (
    <>
      {packs.list.map((pack) => {
        const rows =
          scope === undefined
            ? pack.rows
            : pack.rows.filter(
                (r) =>
                  r.footprint.has(scope) ||
                  [...r.footprint.keys()].some((c) =>
                    graph.outgoing(c, 'parent').some((e) => `${e.dst.kind}.${e.dst.id}` === scope),
                  ),
              );
        return rows.length === 0 ? null : (
          <PackChapter key={pack.id} pack={pack} rows={rows} selected={selected} />
        );
      })}
    </>
  );
}
