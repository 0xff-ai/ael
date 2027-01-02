// The entity's Git history, disclosed in steps. Folded it is one row: its label, how many
// changes, and the latest and by whom. Open, it is a timeline down a hairline rail, newest first, one
// line per commit; the events double as filters, and a commit opens in place to its body, hash,
// author, files and the name the entity went by then.
import { Toggle } from '@base-ui/react/toggle';
import { CaretDownIcon } from '@phosphor-icons/react';
import { clsx } from 'clsx';
import { useId, useState } from 'react';
import type { HistoryGitProvenance } from '../ael/schema';
import { Prose } from '../atoms';
import type { ProvenanceEvent, ProvenanceRow } from './provenance';
import { historySummary, provenanceRows, shortDate } from './provenance';

interface ProvenanceLedgerProps {
  git: HistoryGitProvenance;
  /** The entity's current id; matched names other than it read `as <old name>`. */
  id: string;
  /** The section's label, carried on the folded row (one heading, not two). */
  label?: string;
}

/** Commits listed before "Show all". */
const SHOWN = 8;
/** Files listed in an opened commit before the count of the rest. */
const FILES_SHOWN = 6;

export function ProvenanceLedger({ git, id, label }: ProvenanceLedgerProps) {
  const [open, setOpen] = useState(false);
  const panel = useId();
  if (git.status === 'disabled') {
    return null;
  }
  if (git.status === 'unavailable') {
    return (
      <section data-section={label} className="flex flex-col gap-1.5">
        {label !== undefined && <h3 className="t-section">{label}</h3>}
        <Prose text={git.value} className="t-note" />
      </section>
    );
  }
  const rows = provenanceRows(git, id);
  const thisYear = new Date().getFullYear();
  const { latest, events } = historySummary(rows);
  return (
    <section aria-label={label ?? 'History'} data-section={label} className="flex flex-col">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panel}
        onClick={() => setOpen((o) => !o)}
        className="group -mx-2 flex min-h-9 items-center gap-x-3 px-2 text-left focus-inset hover:bg-panel pointer-coarse:min-h-11"
      >
        {label !== undefined && <h3 className="t-section shrink-0 text-secondary">{label}</h3>}
        <span className="t-body flex min-w-0 flex-1 flex-wrap items-baseline gap-x-1.5">
          <span className="font-medium text-ink">
            {rows.length === 1 ? '1 change' : `${rows.length} changes`}
          </span>
          {latest !== undefined && (
            <span className="min-w-0 truncate text-secondary">
              latest
              {latest.date !== undefined && ` ${shortDate(latest.date, thisYear)}`}
              {latest.author !== undefined && ` by ${latest.author}`}
            </span>
          )}
        </span>
        <CaretDownIcon
          size={12}
          aria-hidden
          className={clsx(
            'shrink-0 text-secondary transition-transform duration-200 group-hover:text-ink',
            open && 'rotate-180',
          )}
        />
      </button>
      <div
        id={panel}
        inert={!open}
        className={clsx(
          'grid transition-[grid-template-rows,opacity] duration-200 ease-out',
          open ? 'grid-rows-[1fr] opacity-100' : 'grid-rows-[0fr] opacity-0',
        )}
      >
        <div className="min-h-0 overflow-hidden">
          {open && <Timeline rows={rows} events={events} thisYear={thisYear} />}
        </div>
      </div>
    </section>
  );
}

/** The event's mark: introduced a filled square, renamed a diamond, amended a bar, referenced a ring. */
function EventMark({ event }: { event: ProvenanceEvent }) {
  const size = 7;
  const half = size / 2;
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      className="shrink-0"
    >
      {event === 'introduced' && <rect width={size} height={size} className="fill-ink" />}
      {event === 'renamed' && (
        <polygon
          points={`${half},0.75 ${size - 0.75},${half} ${half},${size - 0.75} 0.75,${half}`}
          className="fill-none stroke-ink"
          strokeWidth={1.25}
        />
      )}
      {event === 'amended' && (
        <rect x={0} y={size * 0.25} width={size} height={size * 0.5} className="fill-secondary" />
      )}
      {event === 'referenced' && (
        <rect
          x={0.75}
          y={0.75}
          width={size - 1.5}
          height={size - 1.5}
          className="fill-none stroke-tertiary"
          strokeWidth={1.25}
        />
      )}
    </svg>
  );
}

function Timeline({
  rows,
  events,
  thisYear,
}: {
  rows: readonly ProvenanceRow[];
  events: readonly [ProvenanceEvent, number][];
  thisYear: number;
}) {
  const [hidden, setHidden] = useState<ReadonlySet<ProvenanceEvent>>(new Set());
  const [all, setAll] = useState(false);
  const [opened, setOpened] = useState<string>();
  const kept = rows.filter((r) => !hidden.has(r.commit.event));
  const shown = all ? kept : kept.slice(0, SHOWN);
  return (
    <div className="flex flex-col gap-2 pt-2 pb-1">
      {events.length > 1 && (
        // biome-ignore lint/a11y/useSemanticElements: a labelled run of toggles, not a fieldset
        <div role="group" aria-label="Events" className="flex flex-wrap items-center gap-1">
          {events.map(([event]) => (
            <Toggle
              key={event}
              pressed={!hidden.has(event)}
              onPressedChange={(on) =>
                setHidden((previousHidden) => {
                  const next = new Set(previousHidden);
                  if (on) {
                    next.delete(event);
                  } else {
                    next.add(event);
                  }
                  return next;
                })
              }
              className="t-label inline-flex h-6 items-center gap-1.5 border border-transparent px-1.5 text-tertiary focus-inset hover:text-ink data-pressed:border-resting data-pressed:text-ink pointer-coarse:h-9"
            >
              <EventMark event={event} />
              {event}
            </Toggle>
          ))}
        </div>
      )}
      <ol className="relative flex flex-col">
        <span aria-hidden className="absolute top-2 bottom-2 left-[3px] w-px bg-resting" />
        {shown.map((row) => (
          <Commit
            key={row.commit.hash}
            row={row}
            thisYear={thisYear}
            open={opened === row.commit.hash}
            onToggle={() => setOpened((o) => (o === row.commit.hash ? undefined : row.commit.hash))}
          />
        ))}
      </ol>
      {kept.length > SHOWN && (
        <button
          type="button"
          onClick={() => setAll((a) => !a)}
          className="t-label self-start pl-5 text-secondary underline decoration-resting underline-offset-[3px] focus-inset hover:text-ink"
        >
          {all ? 'Show fewer' : `Show all ${kept.length}`}
        </button>
      )}
    </div>
  );
}

function Commit({
  row,
  thisYear,
  open,
  onToggle,
}: {
  row: ProvenanceRow;
  thisYear: number;
  open: boolean;
  onToggle: () => void;
}) {
  const { commit, date, formerly } = row;
  const files = commit.files ?? [];
  return (
    <li className="relative">
      <span aria-hidden className="absolute top-[9px] left-0 flex bg-ground">
        <EventMark event={commit.event} />
      </span>
      <button
        type="button"
        aria-expanded={open}
        onClick={onToggle}
        className="group flex w-full min-w-0 items-baseline gap-3 py-1 pr-1 pl-5 text-left focus-inset hover:bg-panel pointer-coarse:py-2"
      >
        <time dateTime={commit.date} className="t-mono-s w-[68px] shrink-0 text-tertiary">
          {shortDate(date, thisYear)}
        </time>
        <span
          className={clsx(
            't-body min-w-0 flex-1',
            open ? 'text-ink' : 'truncate text-ink group-hover:text-ink',
          )}
        >
          {commit.subject}
        </span>
        <span className="t-label shrink-0 text-tertiary max-sm:hidden">{commit.event}</span>
      </button>
      {open && (
        <div className="flex flex-col gap-1.5 pt-0.5 pb-2 pl-5 sm:pl-[100px]">
          {commit.body !== undefined && commit.body.trim() !== '' && (
            <p className="t-body whitespace-pre-line text-secondary">{commit.body.trim()}</p>
          )}
          <p className="t-mono-s flex flex-wrap gap-x-2 text-secondary">
            <span className="text-ink">{commit.short_hash}</span>
            <span>{commit.author}</span>
            <span>{date}</span>
            <span className="sm:hidden">{commit.event}</span>
            {formerly !== undefined && <span>as {formerly}</span>}
          </p>
          {files.length > 0 && (
            <ul className="flex flex-col">
              {files.slice(0, FILES_SHOWN).map((file) => (
                <li key={file} className="t-mono-s break-all text-tertiary">
                  {file}
                </li>
              ))}
              {files.length > FILES_SHOWN && (
                <li className="t-mono-s text-tertiary">+{files.length - FILES_SHOWN} more</li>
              )}
            </ul>
          )}
        </div>
      )}
    </li>
  );
}
