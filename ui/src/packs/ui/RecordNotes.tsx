// The records beside an entity, as margin notes: each with its glyph, identifier, lifecycle and
// rank, its title, and the owned entity it names. A note unfolds to the whole record in place, or
// opens it in the inspector. Where records span packs, or some are done, the notes filter by pack
// and hide the done; past a dense entity's measure, they become the records table.
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import { ArrowSquareOutIcon, CaretRightIcon } from '@phosphor-icons/react';
import { useState } from 'react';
import { parseKey } from '../../ael/keys';
import { CapsLabel, useScope } from '../../atoms';
import { SEGMENT, SEGMENTS, SWITCH } from '../../chrome/controls';
import { type Linked, linkedTo, type Pack } from '../model';
import { FieldChip, RecordId, RowGlyph } from './Chips';
import { Glyph } from './Glyph';
import { RecordDetail, useInspect, usePacks } from './RecordDetail';
import { RecordTable } from './RecordTable';

/** The records linked to `entity`. */
export function useLinked(entity: string): Linked[] {
  const { graph } = useScope();
  return linkedTo(usePacks(), graph, entity);
}

function Note({
  pack,
  linked,
  open,
  onOpen,
}: {
  pack: Pack;
  linked: Linked;
  open: boolean;
  onOpen: () => void;
}) {
  const inspect = useInspect();
  const { row, via } = linked;
  const viaId = via === undefined ? undefined : (parseKey(via)?.id ?? via);
  return (
    <li data-record={row.key} className="flex min-w-0 flex-col">
      <div className="flex min-w-0 items-start gap-1">
        <button
          type="button"
          aria-expanded={open}
          onClick={onOpen}
          className="flex min-w-0 flex-1 items-start gap-1.5 py-0.5 text-left hover:bg-selection/70 focus-inset"
        >
          <CaretRightIcon
            size={10}
            aria-hidden
            className={`mt-[5px] shrink-0 text-tertiary transition-transform duration-150 ${open ? 'rotate-90' : ''}`}
          />
          <span className="mt-[3px] flex w-3 shrink-0 justify-center">
            <RowGlyph pack={pack} row={row} />
          </span>
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
              <RecordId row={row} />
              {pack.lifecycle !== undefined && (
                <FieldChip pack={pack} row={row} field={pack.lifecycle} />
              )}
              {pack.rank !== undefined && <FieldChip pack={pack} row={row} field={pack.rank} />}
              {viaId !== undefined && (
                <span className="t-mono-s truncate text-tertiary" title={via}>
                  on {viaId.slice(viaId.lastIndexOf(':') + 1)}
                </span>
              )}
            </span>
            <span className="t-note line-clamp-2 text-ink [overflow-wrap:anywhere]">
              {row.title}
            </span>
          </span>
        </button>
        <button
          type="button"
          aria-label={`Inspect ${row.id}`}
          title="Inspect"
          onClick={() => inspect(row.key)}
          className="touch-hit flex size-6 shrink-0 items-center justify-center text-tertiary hover:bg-selection hover:text-ink focus-inset"
        >
          <ArrowSquareOutIcon size={13} aria-hidden />
        </button>
      </div>
      {open && (
        <div className="my-2 ml-5 border-resting border-l pl-3">
          <RecordDetail row={row} source={false} />
        </div>
      )}
    </li>
  );
}

/**
 * The notes for `entity`, or nothing when no record names it. `limit` shows that many until the
 * reader asks for the rest.
 */
export function RecordNotes({
  entity,
  limit,
  label = true,
}: {
  entity: string;
  limit?: number;
  label?: boolean;
}) {
  const packs = usePacks();
  const linked = useLinked(entity);
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [only, setOnly] = useState<string>('');
  const [hideDone, setHideDone] = useState(false);
  const [all, setAll] = useState(false);
  if (linked.length === 0) return null;
  const present = [...new Set(linked.map((l) => l.row.pack))];
  const anyDone = linked.some((l) => l.row.phase === 'done');
  const shown = linked.filter(
    (l) => (only === '' || l.row.pack === only) && !(hideDone && l.row.phase === 'done'),
  );
  const cut = limit !== undefined && !all ? shown.slice(0, limit) : shown;
  const toggle = (key: string) =>
    setOpen((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  return (
    <section
      data-record-notes={entity}
      aria-label="Records"
      className="flex min-w-0 flex-col gap-1.5"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1.5">
        {label && <CapsLabel className="text-secondary">Records</CapsLabel>}
        {present.length > 1 && (
          <ToggleGroup
            aria-label="Pack"
            value={[only]}
            onValueChange={(v) => setOnly(v[0] ?? '')}
            className={SEGMENTS}
          >
            <Toggle value="" className={SEGMENT}>
              All
            </Toggle>
            {present.map((id) => {
              const p = packs.get(id);
              return (
                <Toggle key={id} value={id} className={SEGMENT}>
                  {p !== undefined && (
                    <Glyph
                      ordinal={p.ordinal}
                      size={8}
                      ink={only === id ? 'currentColor' : undefined}
                    />
                  )}
                  {id}
                </Toggle>
              );
            })}
          </ToggleGroup>
        )}
        {anyDone && (
          <Toggle pressed={hideDone} onPressedChange={setHideDone} className={SWITCH}>
            Hide done
          </Toggle>
        )}
      </div>
      <ul className="flex min-w-0 flex-col gap-0.5">
        {cut.map((l) => {
          const p = packs.get(l.row.pack);
          return p === undefined ? null : (
            <Note
              key={l.row.key}
              pack={p}
              linked={l}
              open={open.has(l.row.key)}
              onOpen={() => toggle(l.row.key)}
            />
          );
        })}
      </ul>
      {cut.length < shown.length && (
        <button
          type="button"
          onClick={() => setAll(true)}
          className="t-label self-start text-secondary hover:text-ink hover:underline"
        >
          Show every record
        </button>
      )}
    </section>
  );
}

/** Past this many, an entity's page reads its records as a table. */
const DENSE = 6;

/** An entity page's records: notes, or for a dense entity the table. */
export function EntityRecords({ entity }: { entity: string }) {
  const linked = useLinked(entity);
  const inspect = useInspect();
  const [query, setQuery] = useState('');
  const [group, setGroup] = useState<string | undefined>();
  if (linked.length === 0) return null;
  if (linked.length < DENSE) {
    return (
      <div className="max-w-[640px]">
        <RecordNotes entity={entity} />
      </div>
    );
  }
  return (
    <section aria-label="Records" className="flex min-w-0 flex-col gap-2">
      <CapsLabel className="text-secondary">Records</CapsLabel>
      <RecordTable
        rows={linked.map((l) => l.row)}
        query={query}
        onQuery={setQuery}
        group={group}
        onGroup={setGroup}
        onInspect={inspect}
        storageKey="entity"
        label="Records"
      />
    </section>
  );
}
