// `/w/$ws/pack/$pack?q&preset&group&rec`: one pack's records as a ledger. Every pack the workspace
// enables gets this page from its records alone: its compiled views as presets, its fields as
// columns and facets, its references as a footprint across the components they reach.

import { useNavigate } from '@tanstack/react-router';
import { useGraph } from '../../ael/api';
import { type ShellSearch, shellSearch } from '../../ael/search';
import { Note } from '../../atoms';
import { footprintAxis } from '../../packs/footprint';
import { packsFor, schemaName } from '../../packs/model';
import { Glyph, ownMark } from '../../packs/ui/Glyph';
import { useInspect } from '../../packs/ui/RecordDetail';
import { RecordTable } from '../../packs/ui/RecordTable';
import { Document, SubjectHeader, useSetSearch, useShellLayout } from '../document';
import { oneColumn } from '../frame';

export function PackSubject({
  ws,
  pack: id,
  search,
}: {
  ws: string;
  pack: string;
  search: ShellSearch;
}) {
  const graph = useGraph(ws);
  const pack = packsFor(graph).get(id);
  const set = useSetSearch();
  const navigate = useNavigate();
  const inspect = useInspect();
  const fluid = oneColumn(useShellLayout());
  const pad = fluid ? 'px-5' : 'pr-6 pl-10';
  if (pack === undefined) {
    return (
      <Document label="Pack">
        <div className={pad}>
          <SubjectHeader kicker="Pack" title={id} />
          <Note>This workspace has no records in a pack named {id}.</Note>
        </div>
      </Document>
    );
  }
  const axis = footprintAxis(
    graph,
    pack.rows.map((r) => r.footprint),
  );
  return (
    <Document label={`${pack.id} pack`}>
      <div className={`flex min-w-0 flex-col gap-5 ${pad}`}>
        {/* A pack with a mark of its own (Work) wears its texture: hi-vis tape across the head. */}
        {ownMark(pack.ordinal) && <div aria-hidden className="work-band -mb-2 h-2 w-24" />}
        <SubjectHeader
          kicker="Pack"
          title={
            <span className="inline-flex items-center gap-2.5">
              <Glyph ordinal={pack.ordinal} size={16} />
              {pack.id}
            </span>
          }
        >
          <span className="flex flex-wrap gap-x-3 gap-y-1">
            {pack.schemas.map((s) => (
              <span key={s} className="t-mono-s text-secondary" title={s}>
                {schemaName(s)}
              </span>
            ))}
          </span>
        </SubjectHeader>
        <RecordTable
          pack={pack}
          rows={pack.rows}
          query={search.q ?? ''}
          // Typing refines one place in history, not one per pause.
          onQuery={(q) =>
            void navigate({
              to: '.',
              search: (prev) => ({ ...shellSearch.parse(prev), q: q === '' ? undefined : q }),
              replace: true,
              resetScroll: false,
            })
          }
          views={pack.views}
          preset={search.preset}
          onPreset={(preset) => set({ preset })}
          group={search.group}
          onGroup={(group) => set({ group })}
          axis={axis}
          selected={search.rec}
          onInspect={inspect}
          storageKey={`pack.${pack.id}`}
          label={`${pack.id} records`}
        />
      </div>
    </Document>
  );
}
