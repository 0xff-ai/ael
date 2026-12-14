// One pack record in full: its identifier, schema and pack, its title and statement, every field
// (entity references as `Ref`s, record links as links to those records) and its `.ael` source.
import { XIcon } from '@phosphor-icons/react';
import { useQuery } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { fullSourceQuery } from '../../ael/api';
import { parseKey } from '../../ael/keys';
import { shellSearch } from '../../ael/search';
import { FileLink, Note, Prose, useScope } from '../../atoms';
import { RefList, Row, Rows } from '../../document/layout';
import { SourceLines } from '../../document/SourceSnippet';
import { STATEMENT_FIELDS, TITLE_FIELDS } from '../conventions';
import { type Pack, type PackRow, type Packs, packsFor, schemaName } from '../model';
import { blockEnd, declarationLine } from '../source';
import { FieldChip, PackChip, RecordId, RowGlyph, ValueChip } from './Chips';

export const usePacks = (): Packs => packsFor(useScope().graph);

/** Inspects `key` (or closes the inspection) where the reader is. */
export function useInspect(): (key: string | undefined) => void {
  const navigate = useNavigate();
  return (key) =>
    void navigate({
      to: '.',
      search: (prev) => ({ ...shellSearch.parse(prev), rec: key }),
      hash: true,
      hashScrollIntoView: false,
      resetScroll: false,
    });
}

/** A link to another record of the pack: inspects it. A dangling id stays plain, dashed. */
export function RecordLink({ rowKey }: { rowKey: string }) {
  const packs = usePacks();
  const inspect = useInspect();
  const row = packs.row(rowKey);
  const pack = row === undefined ? undefined : packs.get(row.pack);
  if (row === undefined || pack === undefined) {
    return (
      <span className="t-mono-s text-secondary underline decoration-dashed underline-offset-[3px]">
        {rowKey.replace(/^\?/, '')}
      </span>
    );
  }
  return (
    <button
      type="button"
      onClick={() => inspect(row.key)}
      className="inline-flex min-w-0 items-center gap-1.5 text-left hover:underline hover:decoration-accent hover:underline-offset-[3px]"
    >
      <RowGlyph pack={pack} row={row} base={9} />
      <span className="t-body truncate">{row.title}</span>
    </button>
  );
}

/** The record's own block of `.ael`, found even where the engine's line is the file's first. */
export function RecordSource({ row }: { row: PackRow }) {
  const { ws } = useScope();
  const file = row.loc?.file;
  const source = useQuery({ ...fullSourceQuery(ws, file ?? ''), enabled: file !== undefined });
  if (file === undefined) return null;
  const lines = source.data?.lines;
  const start = lines === undefined ? undefined : declarationLine(lines, row);
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <FileLink path={file} suffix={start === undefined ? undefined : `:${start}`} />
      {lines !== undefined && start !== undefined && (
        <div className="min-w-0 overflow-x-auto">
          <SourceLines
            file={file}
            start={start}
            lines={lines.slice(start - 1, blockEnd(lines, start))}
          />
        </div>
      )}
      {source.error !== null && <Note>{source.error.message}</Note>}
    </div>
  );
}

const HEADED = new Set<string>([...TITLE_FIELDS, ...STATEMENT_FIELDS]);

const SCALAR_CHIPS = (pack: Pack, row: PackRow) =>
  Object.entries(row.values).filter(
    ([name, v]) =>
      pack.fields.find((f) => f.name === name)?.type === 'enum' && typeof v === 'string',
  );

/** A record's fields as label/value rows: references, links, gates, prose and lists. */
export function RecordFields({ pack, row }: { pack: Pack; row: PackRow }) {
  const enums = new Set(SCALAR_CHIPS(pack, row).map(([n]) => n));
  // The title and statement head the record; the rest are its fields.
  const rest = Object.entries(row.values).filter(([name]) => !enums.has(name) && !HEADED.has(name));
  return (
    <Rows>
      {row.refs.map((r) => (
        <Row key={r.field} label={r.field}>
          <RefList keys={r.keys.flatMap((k) => parseKey(k) ?? [])} />
        </Row>
      ))}
      {row.links.map((l) => (
        <Row key={l.field} label={l.field}>
          <span className="flex flex-col gap-1">
            {l.rows.map((k) => (
              <RecordLink key={k} rowKey={k} />
            ))}
          </span>
        </Row>
      ))}
      {rest.map(([name, v]) => (
        <Row key={name} label={name}>
          {Array.isArray(v) ? (
            v.every((x) => !/\s/.test(x)) ? (
              <span className="flex flex-wrap gap-1">
                {v.map((x) => (
                  <ValueChip key={x} value={x} />
                ))}
              </span>
            ) : (
              <ul className="flex list-[square] flex-col gap-1 pl-4 marker:text-tertiary">
                {v.map((x) => (
                  <li key={x} className="t-body">
                    <Prose text={x} />
                  </li>
                ))}
              </ul>
            )
          ) : (
            <Prose text={String(v)} />
          )}
        </Row>
      ))}
    </Rows>
  );
}

/** The record's head: glyph, identifier, schema and pack, then its enum facts as chips. */
export function RecordHead({ pack, row }: { pack: Pack; row: PackRow }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <RowGlyph pack={pack} row={row} base={12} />
        <RecordId row={row} />
        <span className="t-mono-s text-secondary">{schemaName(row.schema)}</span>
        <PackChip pack={pack} />
      </div>
      <div className="flex flex-wrap items-center gap-1.5">
        {SCALAR_CHIPS(pack, row).map(([name]) => (
          <span key={name} className="inline-flex items-center gap-1" title={name}>
            <FieldChip pack={pack} row={row} field={name} />
          </span>
        ))}
      </div>
    </div>
  );
}

/** The whole record: in the inspector, a table's unfolded row, or a sheet. */
export function RecordDetail({
  row,
  onClose,
  source = true,
}: {
  row: PackRow;
  onClose?: () => void;
  /** Show the `.ael` block (the inspector does; an unfolded table row may leave it out). */
  source?: boolean;
}) {
  const pack = usePacks().get(row.pack);
  if (pack === undefined) return null;
  return (
    <article
      data-testid="record-detail"
      data-record={row.key}
      className="@container flex min-w-0 flex-col gap-3"
    >
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <RecordHead pack={pack} row={row} />
        </div>
        {onClose !== undefined && (
          <button
            type="button"
            aria-label="Close record"
            onClick={onClose}
            className="touch-hit -mt-1 -mr-1 flex size-7 shrink-0 items-center justify-center text-secondary hover:bg-selection hover:text-ink focus-inset"
          >
            <XIcon size={14} aria-hidden />
          </button>
        )}
      </div>
      <h2 className="t-subtitle [overflow-wrap:anywhere]">
        <Prose text={row.title} className="" />
      </h2>
      {row.statement !== undefined && <Prose text={row.statement} />}
      <RecordFields pack={pack} row={row} />
      {source && <RecordSource row={row} />}
    </article>
  );
}
