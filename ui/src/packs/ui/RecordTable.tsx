// A pack's records as a table: identifiers and colour-coded facts in columns the reader picks and
// orders, sorted by a header, narrowed by a `key=value` query, facets or a compiled view, grouped
// by any enum, record link or reference, and unfolded in place to the whole record. Narrower than
// a table reads, the rows become cards. Every column comes from the records' own fields.
import { Checkbox } from '@base-ui/react/checkbox';
import { Popover } from '@base-ui/react/popover';
import { Toggle } from '@base-ui/react/toggle';
import { ToggleGroup } from '@base-ui/react/toggle-group';
import {
  ArrowDownIcon,
  ArrowSquareOutIcon,
  ArrowUpIcon,
  CaretDownIcon,
  CaretRightIcon,
  CheckIcon,
  ColumnsIcon,
  FunnelSimpleIcon,
  MagnifyingGlassIcon,
  XIcon,
} from '@phosphor-icons/react';
import {
  type ColumnDef,
  type ColumnOrderState,
  type ColumnVisibilityState,
  columnOrderingFeature,
  columnVisibilityFeature,
  createSortedRowModel,
  rowSortingFeature,
  type SortingState,
  tableFeatures,
  useTable,
} from '@tanstack/react-table';
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { parseKey } from '../../ael/keys';
import { Note, Ref, useScope } from '../../atoms';
import { Choice } from '../../chrome/Choice';
import { SEGMENT, SEGMENTS } from '../../chrome/controls';
import { footprintOnAxis, type Reach } from '../footprint';
import {
  cellText,
  type FieldInfo,
  type Pack,
  type PackRow,
  type PackView,
  schemaName,
} from '../model';
import {
  comparator,
  defaultOrder,
  facetFields,
  facetOf,
  facetValues,
  filterRows,
  groupFields,
  groupRows,
  withFacet,
} from '../query';
import { FieldChip, PackChip, PhaseChip, RankChip, RecordId, RowGlyph, ValueChip } from './Chips';
import { RecordDetail, RecordLink, usePacks } from './RecordDetail';

const features = tableFeatures({
  rowSortingFeature,
  columnVisibilityFeature,
  columnOrderingFeature,
  sortedRowModel: createSortedRowModel(),
});
type F = typeof features;

/** Narrower than this, rows are cards. */
const CARDS_BELOW = 520;
const CELL = 11;

export interface RecordTableProps {
  /** The pack the rows are of; absent: the rows span packs (an entity's records). */
  pack?: Pack;
  rows: readonly PackRow[];
  query: string;
  onQuery: (query: string) => void;
  /** Compiled views offered as presets. */
  views?: readonly PackView[];
  preset?: string;
  onPreset?: (preset: string | undefined) => void;
  /** Grouping field; `none` flat; absent: the pack's own. */
  group?: string;
  onGroup?: (group: string | undefined) => void;
  /** The footprint stripe's components; absent: no stripe. */
  axis?: readonly string[];
  /** The inspected record. */
  selected?: string;
  onInspect: (key: string) => void;
  /** Where the reader's column choices are kept. */
  storageKey: string;
  /** Columns shown before the reader picks any. */
  initialColumns?: readonly string[];
  label: string;
}

interface Prefs {
  visibility?: ColumnVisibilityState;
  order?: ColumnOrderState;
}

function readPrefs(key: string): Prefs {
  try {
    return JSON.parse(localStorage.getItem(`ael.records.${key}`) ?? '{}') as Prefs;
  } catch {
    return {};
  }
}

function writePrefs(key: string, prefs: Prefs) {
  try {
    localStorage.setItem(`ael.records.${key}`, JSON.stringify(prefs));
  } catch {}
}

function useWidth(ref: React.RefObject<HTMLElement | null>): number {
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) return;
    setW(el.clientWidth);
    const o = new ResizeObserver(() => setW(el.clientWidth));
    o.observe(el);
    return () => o.disconnect();
  }, [ref]);
  return w;
}

/** Every field the rows' packs know, merged by name. */
function fieldsOf(packs: readonly Pack[]): FieldInfo[] {
  const by = new Map<string, FieldInfo>();
  for (const p of packs) {
    for (const f of p.fields) {
      const had = by.get(f.name);
      by.set(
        f.name,
        had === undefined
          ? f
          : {
              ...had,
              values: [...new Set([...had.values, ...f.values])],
              set: had.set + f.set,
              ...(had.description === undefined && f.description !== undefined
                ? { description: f.description }
                : {}),
            },
      );
    }
  }
  return [...by.values()];
}

const shortId = (key: string) => {
  const id = parseKey(key)?.id ?? key;
  return id.slice(id.lastIndexOf(':') + 1);
};

const REACH_FILL: Record<Reach, string> = {
  direct: 'bg-ink',
  inner: 'bg-secondary',
  soft: 'border border-secondary',
};

/** The stripe: one cell per component, filled by how the record reaches it. */
function Stripe({
  axis,
  row,
  on,
  onPick,
}: {
  axis: readonly string[];
  row: PackRow;
  on: readonly string[];
  onPick: (component: string) => void;
}) {
  const { graph } = useScope();
  const set = new Set(axis);
  const reach = footprintOnAxis(graph, set, row.footprint);
  return (
    <span className="flex items-center gap-[2px]">
      {axis.map((c) => {
        const id = shortId(c);
        const r = reach.get(c);
        const picked = on.some((o) => c.endsWith(`.${o}`) || c === o);
        return (
          <button
            key={c}
            type="button"
            title={r === undefined ? id : `${id}: ${r}`}
            aria-label={r === undefined ? id : `${id}, ${r}`}
            aria-pressed={picked}
            onClick={(e) => {
              e.stopPropagation();
              onPick(c);
            }}
            className={`relative block shrink-0 ${picked ? 'outline outline-1 outline-accent' : ''}`}
            style={{ width: CELL, height: CELL }}
          >
            <span
              className={`absolute inset-[1px] ${r === undefined ? 'border-resting border-b' : REACH_FILL[r]}`}
            />
          </button>
        );
      })}
    </span>
  );
}

function StripeHead({ axis }: { axis: readonly string[] }) {
  return (
    <span className="flex items-end gap-[2px]">
      {axis.map((c) => (
        <span
          key={c}
          className="t-mono-s block max-h-24 shrink-0 overflow-hidden text-secondary [writing-mode:vertical-rl] rotate-180"
          style={{ width: CELL, lineHeight: `${CELL}px` }}
          title={shortId(c)}
        >
          {shortId(c)}
        </span>
      ))}
    </span>
  );
}

/** A record-link or reference cell: titles, wrapping. */
function LinkCell({ row, field }: { row: PackRow; field: string }) {
  const link = row.links.find((l) => l.field === field);
  if (link !== undefined) {
    return (
      <span className="flex min-w-0 flex-col gap-0.5">
        {link.rows.map((k) => (
          <RecordLink key={k} rowKey={k} />
        ))}
      </span>
    );
  }
  const ref = row.refs.find((r) => r.field === field);
  if (ref === undefined) return null;
  return (
    <span className="flex min-w-0 flex-wrap gap-x-2 gap-y-0.5">
      {ref.keys.map((k) => (
        <Ref key={k} entityKey={k} fit />
      ))}
    </span>
  );
}

function Cell({ pack, row, field }: { pack: Pack; row: PackRow; field: FieldInfo }) {
  if (field.type === 'link' || field.type === 'ref')
    return <LinkCell row={row} field={field.name} />;
  const v = row.values[field.name];
  if (v === undefined) return null;
  if (field.type === 'text') {
    return <span className="t-note line-clamp-2 [overflow-wrap:anywhere]">{String(v)}</span>;
  }
  return <FieldChip pack={pack} row={row} field={field.name} />;
}

/** A group's heading value, worn as its records wear it. */
function GroupValue({ pack, field, value }: { pack?: Pack; field: string; value?: string }) {
  const packs = usePacks();
  if (value === undefined) return <Note>unset</Note>;
  if (packs.row(value) !== undefined || value.startsWith('?')) return <RecordLink rowKey={value} />;
  if (pack !== undefined && field === pack.lifecycle) {
    const row = pack.rows.find((r) => r.lifecycle === value);
    return <PhaseChip pack={pack} value={value} phase={row?.phase ?? 'other'} />;
  }
  if (pack !== undefined && field === pack.rank) return <RankChip value={value} />;
  if (parseKey(value) !== null) return <Ref entityKey={value} />;
  if (field === 'pack') {
    const p = packs.get(value);
    if (p !== undefined) return <PackChip pack={p} />;
  }
  return <ValueChip value={field === 'schema' ? schemaName(value) : value} strong />;
}

const POPUP =
  'surface-popup motion-popup max-h-[min(480px,var(--available-height))] overflow-y-auto p-2';
const TOOL =
  't-label inline-flex h-7 shrink-0 items-center gap-1.5 border border-resting px-2 text-secondary hover:bg-selection hover:text-ink focus-inset data-[popup-open]:bg-selection pointer-coarse:h-9';

function Check({
  checked,
  onChange,
  children,
  disabled = false,
}: {
  checked: boolean;
  onChange: (on: boolean) => void;
  children: ReactNode;
  disabled?: boolean;
}) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: Base UI's checkbox is the control
    <label
      className={`flex min-w-0 cursor-pointer items-center gap-2 px-1 py-0.5 hover:bg-selection pointer-coarse:py-2 ${disabled ? 'opacity-50' : ''}`}
    >
      <Checkbox.Root
        checked={checked}
        disabled={disabled}
        onCheckedChange={(on) => onChange(on === true)}
        className="flex size-3.5 shrink-0 items-center justify-center border border-rail data-checked:border-ink data-checked:bg-invert"
      >
        <Checkbox.Indicator className="text-on-invert">
          <CheckIcon size={10} weight="bold" aria-hidden />
        </Checkbox.Indicator>
      </Checkbox.Root>
      {children}
    </label>
  );
}

function Facets({
  pack,
  packs,
  query,
  onQuery,
}: {
  pack?: Pack;
  packs: readonly Pack[];
  query: string;
  onQuery: (q: string) => void;
}) {
  // Several packs: each pack's facets, merged by field name, their values unioned.
  const scope = pack === undefined ? packs : [pack];
  const fields = [...new Set(scope.flatMap((p) => facetFields(p).map((f) => f.name)))];
  const extra = pack === undefined && packs.length > 1 ? ['pack'] : [];
  const values = (f: string) =>
    f === 'pack'
      ? packs.map((p) => p.id)
      : [
          ...new Set(
            scope.flatMap((p) => (p.fields.some((x) => x.name === f) ? facetValues(p, f) : [])),
          ),
        ];
  const all = [...extra, ...fields];
  if (all.length === 0) return null;
  const active = all.some((f) => facetOf(query, f).length > 0);
  return (
    <Popover.Root>
      <Popover.Trigger className={`${TOOL} ${active ? 'text-ink' : ''}`}>
        <FunnelSimpleIcon size={13} weight={active ? 'fill' : 'regular'} aria-hidden />
        Facets
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="start"
          sideOffset={4}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup
            className={`${POPUP} flex w-[min(560px,calc(100vw-16px))] flex-wrap gap-x-5 gap-y-3`}
          >
            {all.map((f) => {
              const picked = facetOf(query, f);
              const desc = scope
                .find((p) => p.fields.some((x) => x.name === f))
                ?.fields.find((x) => x.name === f)?.description;
              return (
                <fieldset key={f} className="flex min-w-[140px] flex-col gap-0.5">
                  <legend className="t-caps mb-1 text-secondary" title={desc}>
                    {f}
                  </legend>
                  {values(f).map((v) => (
                    <Check
                      key={v}
                      checked={picked.includes(v)}
                      onChange={(on) =>
                        onQuery(
                          withFacet(query, f, on ? [...picked, v] : picked.filter((x) => x !== v)),
                        )
                      }
                    >
                      <GroupValue
                        pack={scope.find((p) => p.fields.some((x) => x.name === f))}
                        field={f}
                        value={
                          scope.some((p) => p.rows.some((r) => r.key === `${p.id}:${v}`))
                            ? `${scope.find((p) => p.rows.some((r) => r.key === `${p.id}:${v}`))?.id}:${v}`
                            : v
                        }
                      />
                    </Check>
                  ))}
                </fieldset>
              );
            })}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

function Columns({
  ids,
  names,
  descriptions,
  visible,
  onVisible,
  onMove,
}: {
  ids: readonly string[];
  names: Readonly<Record<string, string>>;
  descriptions: Readonly<Record<string, string | undefined>>;
  visible: (id: string) => boolean;
  onVisible: (id: string, on: boolean) => void;
  onMove: (id: string, by: -1 | 1) => void;
}) {
  return (
    <Popover.Root>
      <Popover.Trigger className={TOOL}>
        <ColumnsIcon size={13} aria-hidden />
        Columns
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="end"
          sideOffset={4}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup className={`${POPUP} flex w-[260px] flex-col`}>
            {ids.map((id, i) => (
              <div key={id} className="flex items-center gap-1" title={descriptions[id]}>
                <div className="min-w-0 flex-1">
                  <Check
                    checked={visible(id)}
                    disabled={id === 'id'}
                    onChange={(on) => onVisible(id, on)}
                  >
                    <span className="t-mono-s truncate">{names[id] ?? id}</span>
                  </Check>
                </div>
                <button
                  type="button"
                  aria-label={`Move ${names[id] ?? id} up`}
                  disabled={i === 0}
                  onClick={() => onMove(id, -1)}
                  className="touch-hit flex size-6 items-center justify-center text-secondary hover:bg-selection hover:text-ink disabled:opacity-30"
                >
                  <ArrowUpIcon size={12} aria-hidden />
                </button>
                <button
                  type="button"
                  aria-label={`Move ${names[id] ?? id} down`}
                  disabled={i === ids.length - 1}
                  onClick={() => onMove(id, 1)}
                  className="touch-hit flex size-6 items-center justify-center text-secondary hover:bg-selection hover:text-ink disabled:opacity-30"
                >
                  <ArrowDownIcon size={12} aria-hidden />
                </button>
              </div>
            ))}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

export function RecordTable(props: RecordTableProps) {
  const { rows, query, onQuery, axis, selected, onInspect, storageKey } = props;
  const all = usePacks();
  const rowPacks =
    props.pack !== undefined
      ? [props.pack]
      : [...new Set(rows.map((r) => r.pack))].flatMap((p) => all.get(p) ?? []);
  // Rows of one pack read as that pack's table: its facets, groups and order.
  const pack = props.pack ?? (rowPacks.length === 1 ? rowPacks[0] : undefined);
  const packOf = (r: PackRow): Pack | undefined => all.get(r.pack);
  const fields = fieldsOf(rowPacks);
  const box = useRef<HTMLDivElement>(null);
  const width = useWidth(box);
  const cards = width > 0 && width < CARDS_BELOW;

  // Narrowed: the preset's rows, then the query.
  const view = props.views?.find((v) => v.name === props.preset);
  const filtered = filterRows(rows, { query, ...(view === undefined ? {} : { view: view.rows }) });
  const ordered = [...filtered].sort((a, b) => {
    const pa = packOf(a);
    const pb = packOf(b);
    if (pa === undefined || pb === undefined || pa !== pb) {
      return (pa?.ordinal ?? 0) - (pb?.ordinal ?? 0);
    }
    return defaultOrder(pa)(a, b);
  });

  const columns: ColumnDef<F, PackRow>[] = [
    {
      id: 'id',
      header: 'ID',
      accessorFn: (r) => r.id,
      sortFn: (a, b) => a.original.id.localeCompare(b.original.id),
      enableHiding: false,
    },
    {
      id: 'title',
      header: 'Title',
      accessorFn: (r) => r.title,
      sortFn: (a, b) => a.original.title.localeCompare(b.original.title),
    },
    ...(rowPacks.length > 1
      ? [
          {
            id: 'pack',
            header: 'Pack',
            accessorFn: (r: PackRow) => r.pack,
          } satisfies ColumnDef<F, PackRow>,
        ]
      : []),
    {
      id: 'schema',
      header: 'Schema',
      accessorFn: (r) => r.schema,
    },
    ...fields.map(
      (f): ColumnDef<F, PackRow> => ({
        id: f.name,
        header: f.name,
        // Missing values sort last in either direction.
        accessorFn: (r) => cellText(r, f.name)[0],
        sortUndefined: 'last',
        sortFn: (a, b) => {
          const p = packOf(a.original);
          if (p === undefined || p !== packOf(b.original)) {
            return (cellText(a.original, f.name)[0] ?? '￿').localeCompare(
              cellText(b.original, f.name)[0] ?? '￿',
            );
          }
          return comparator(p, f.name)(a.original, b.original);
        },
      }),
    ),
    ...(axis !== undefined && axis.length > 0
      ? [
          {
            id: 'footprint',
            header: 'Footprint',
            accessorFn: (r: PackRow) => r.footprint.size,
            enableSorting: false,
          } satisfies ColumnDef<F, PackRow>,
        ]
      : []),
  ];
  const ids = columns.map((c) => c.id ?? '');
  const names: Record<string, string> = Object.fromEntries(
    columns.map((c) => [c.id ?? '', typeof c.header === 'string' ? c.header : (c.id ?? '')]),
  );

  // Columns shown before the reader chooses: the identity, the lifecycle and rank, the grouping,
  // the references (a pack without a lifecycle is read by what it binds), the footprint.
  const lead = rowPacks.flatMap((p) => [p.lifecycle, p.rank]).filter((x) => x !== undefined);
  const refs = fields.filter((f) => f.type === 'ref').map((f) => f.name);
  const initial = new Set(
    props.initialColumns ?? [
      'id',
      'title',
      // Several packs: the glyph's shape and the grouping already say which.
      ...lead,
      ...(lead.length === 0 ? refs.slice(0, 2) : []),
      ...(lead.length === 0 && rowPacks.some((p) => p.schemas.length > 1) ? ['schema'] : []),
      'footprint',
    ],
  );
  const [prefs, setPrefs] = useState<Prefs>(() => readPrefs(storageKey));
  const visibility: ColumnVisibilityState =
    prefs.visibility ?? Object.fromEntries(ids.map((id) => [id, initial.has(id)]));
  // The natural order: identity, the lifecycle and rank, the rest, the footprint last.
  const natural = [
    ...ids.filter((id) => id === 'id' || id === 'title' || id === 'pack'),
    ...lead.filter((id) => ids.includes(id)),
    ...ids.filter((id) => !['id', 'title', 'pack', 'footprint'].includes(id) && !lead.includes(id)),
    ...ids.filter((id) => id === 'footprint'),
  ];
  const order: ColumnOrderState = [
    ...(prefs.order ?? []).filter((id) => ids.includes(id)),
    ...natural.filter((id) => !(prefs.order ?? []).includes(id)),
  ];
  const save = (next: Prefs) => {
    setPrefs(next);
    writePrefs(storageKey, next);
  };
  const [sorting, setSorting] = useState<SortingState>([]);
  // Rows unfolded in place to the whole record.
  const [unfolded, setUnfolded] = useState<ReadonlySet<string>>(new Set());
  const isOpen = (key: string) => unfolded.has(key);
  const toggleOpen = (key: string) =>
    setUnfolded((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const table = useTable({
    features,
    columns,
    data: ordered,
    getRowId: (r) => r.key,
    state: { sorting, columnVisibility: visibility, columnOrder: order },
    onSortingChange: setSorting,
    onColumnVisibilityChange: (u) => {
      const next = typeof u === 'function' ? u(visibility) : u;
      save({ ...prefs, visibility: next });
    },
    onColumnOrderChange: (u) => {
      const next = typeof u === 'function' ? u(order) : u;
      save({ ...prefs, order: next });
    },
  });

  const flat = table.getRowModel().rows;
  const byKey = new Map(flat.map((r) => [r.id, r]));
  const groupField =
    props.group === 'none'
      ? undefined
      : (props.group ??
        (pack === undefined ? (rowPacks.length > 1 ? 'pack' : undefined) : pack.group));
  const groups =
    groupField === undefined
      ? [{ rows: flat.map((r) => r.original) }]
      : pack !== undefined
        ? groupRows(
            pack,
            flat.map((r) => r.original),
            groupField,
          )
        : [
            ...Map.groupBy(
              flat.map((r) => r.original),
              (r) => cellText(r, groupField)[0],
            ),
          ].map(([value, rs]) => ({ ...(value === undefined ? {} : { value }), rows: rs }));
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set());
  const groupKey = (v: string | undefined) => v ?? '\u0000';
  const toggleGroup = (v: string | undefined) =>
    setFolded((prev) => {
      const next = new Set(prev);
      const k = groupKey(v);
      if (next.has(k)) next.delete(k);
      else next.add(k);
      return next;
    });

  const [draft, setDraft] = useDebounced(query, onQuery);
  const on = facetOf(query, 'on');
  const pickComponent = (c: string) => {
    const id = parseKey(c)?.id ?? c;
    onQuery(withFacet(query, 'on', on.includes(id) ? on.filter((x) => x !== id) : [...on, id]));
  };
  const visibleCols = table.getVisibleLeafColumns();
  const colField = new Map(fields.map((f) => [f.name, f]));
  const groupChoices = [
    ...(pack === undefined
      ? ['pack', ...new Set(rowPacks.flatMap((p) => groupFields(p)))]
      : groupFields(pack)),
  ];

  const cell = (r: PackRow, id: string): ReactNode => {
    const p = packOf(r);
    if (p === undefined) return null;
    switch (id) {
      case 'id':
        return (
          <span className="flex min-w-0 items-center gap-1.5">
            <button
              type="button"
              aria-expanded={isOpen(r.key)}
              aria-label={`${isOpen(r.key) ? 'Fold' : 'Unfold'} ${r.id}`}
              onClick={() => toggleOpen(r.key)}
              className="-ml-1 flex size-4 shrink-0 items-center justify-center text-tertiary hover:text-ink focus-inset"
            >
              <CaretRightIcon
                size={10}
                aria-hidden
                className={`transition-transform duration-150 ${isOpen(r.key) ? 'rotate-90' : ''}`}
              />
            </button>
            <span className="flex w-3 shrink-0 justify-center">
              <RowGlyph pack={p} row={r} />
            </span>
            <RecordId row={r} />
          </span>
        );
      case 'title':
        return <span className="t-body line-clamp-2 [overflow-wrap:anywhere]">{r.title}</span>;
      case 'pack':
        return <PackChip pack={p} />;
      case 'schema':
        return <span className="t-mono-s text-secondary">{schemaName(r.schema)}</span>;
      case 'footprint':
        return axis === undefined ? null : (
          <Stripe axis={axis} row={r} on={on} onPick={pickComponent} />
        );
    }
    const f = colField.get(id);
    return f === undefined ? null : <Cell pack={p} row={r} field={f} />;
  };

  const toolbar = (
    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-2">
      {props.views !== undefined && props.views.length > 0 && props.onPreset !== undefined && (
        <ToggleGroup
          aria-label="View"
          value={[props.preset ?? '']}
          onValueChange={(v) => {
            const next = v[0];
            props.onPreset?.(next === '' ? undefined : next);
          }}
          className={`${SEGMENTS} shrink-0`}
        >
          <Toggle value="" className={SEGMENT}>
            All
          </Toggle>
          {props.views.map((v) => (
            <Toggle key={v.name} value={v.name} className={SEGMENT} title={v.description}>
              <span className="t-mono-s text-current">{v.name}</span>
            </Toggle>
          ))}
        </ToggleGroup>
      )}
      <label className="flex h-7 min-w-[180px] flex-1 items-center gap-1.5 border border-resting bg-ground px-2 focus-within:border-ink pointer-coarse:h-9">
        <MagnifyingGlassIcon size={13} aria-hidden className="shrink-0 text-tertiary" />
        <input
          type="search"
          aria-label={`Filter ${props.label}`}
          placeholder="key=value or text"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          spellCheck={false}
          className="t-mono-s min-w-0 flex-1 bg-transparent outline-none placeholder:text-tertiary [&::-webkit-search-cancel-button]:hidden"
        />
        {draft !== '' && (
          <button
            type="button"
            aria-label="Clear filter"
            onClick={() => {
              setDraft('');
              onQuery('');
            }}
            className="flex size-5 items-center justify-center text-secondary hover:text-ink"
          >
            <XIcon size={12} aria-hidden />
          </button>
        )}
      </label>
      <Facets pack={pack} packs={rowPacks} query={query} onQuery={onQuery} />
      {props.onGroup !== undefined && groupChoices.length > 0 && (
        <Choice
          label="Group"
          value={groupField ?? 'none'}
          items={[
            { value: 'none', label: 'None' },
            ...groupChoices.map((g) => ({ value: g, label: g })),
          ]}
          onChange={(v) => props.onGroup?.(v === (pack?.group ?? 'none') ? undefined : v)}
          width="w-[140px]"
        />
      )}
      {!cards && (
        <Columns
          ids={order}
          names={names}
          descriptions={Object.fromEntries(fields.map((f) => [f.name, f.description]))}
          visible={(id) => visibility[id] !== false && (visibility[id] === true || initial.has(id))}
          onVisible={(id, v) => table.getColumn(id)?.toggleVisibility(v)}
          onMove={(id, by) => {
            const i = order.indexOf(id);
            const j = i + by;
            if (i < 0 || j < 0 || j >= order.length) return;
            const next = [...order];
            next.splice(i, 1);
            next.splice(j, 0, id);
            table.setColumnOrder(next);
          }}
        />
      )}
    </div>
  );

  const groupHead = (g: { value?: string }) =>
    groupField === undefined ? null : (
      <div className="flex min-w-0 items-center gap-2 py-1.5">
        <button
          type="button"
          aria-expanded={!folded.has(groupKey(g.value))}
          aria-label={`${folded.has(groupKey(g.value)) ? 'Unfold' : 'Fold'} ${groupField} ${g.value ?? 'unset'}`}
          onClick={() => toggleGroup(g.value)}
          className="touch-hit flex size-5 shrink-0 items-center justify-center text-secondary hover:bg-selection hover:text-ink focus-inset"
        >
          {folded.has(groupKey(g.value)) ? (
            <CaretRightIcon size={11} aria-hidden />
          ) : (
            <CaretDownIcon size={11} aria-hidden />
          )}
        </button>
        <span className="t-caps shrink-0 text-tertiary">{groupField}</span>
        <span className="flex min-w-0 items-center">
          <GroupValue
            pack={pack ?? rowPacks.find((p) => p.lifecycle === groupField || p.rank === groupField)}
            field={groupField}
            value={g.value}
          />
        </span>
      </div>
    );

  const inspectButton = (r: PackRow) => (
    <button
      type="button"
      aria-label={`Inspect ${r.id}`}
      title="Inspect"
      onClick={(e) => {
        e.stopPropagation();
        onInspect(r.key);
      }}
      className="touch-hit flex size-6 shrink-0 items-center justify-center text-tertiary hover:bg-selection hover:text-ink focus-inset"
    >
      <ArrowSquareOutIcon size={13} aria-hidden />
    </button>
  );

  const empty = ordered.length === 0 && <Note className="px-1 py-3">No records match.</Note>;

  return (
    <div ref={box} className="flex min-w-0 flex-col gap-3" data-testid="record-table">
      {toolbar}
      {cards ? (
        <ul className="flex min-w-0 flex-col border-resting border-t">
          {groups.map((g) => (
            <li key={groupKey(g.value)} className="flex min-w-0 flex-col border-resting border-b">
              {groupHead(g)}
              {!folded.has(groupKey(g.value)) && (
                <ul className="flex flex-col">
                  {g.rows.map((r) => {
                    const open = isOpen(r.key);
                    const p = packOf(r);
                    if (p === undefined) return null;
                    return (
                      <li
                        key={r.key}
                        data-record={r.key}
                        className={`flex min-w-0 flex-col gap-1 border-resting border-t py-2 ${selected === r.key ? 'bg-selection' : ''}`}
                      >
                        <div className="flex min-w-0 items-start gap-2">
                          <button
                            type="button"
                            aria-expanded={open}
                            onClick={() => toggleOpen(r.key)}
                            className="flex min-w-0 flex-1 flex-col gap-1 text-left focus-inset"
                          >
                            <span className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
                              <RowGlyph pack={p} row={r} />
                              <RecordId row={r} />
                              {p.lifecycle !== undefined && (
                                <FieldChip pack={p} row={r} field={p.lifecycle} />
                              )}
                              {p.rank !== undefined && (
                                <FieldChip pack={p} row={r} field={p.rank} />
                              )}
                            </span>
                            <span className="t-body [overflow-wrap:anywhere]">{r.title}</span>
                          </button>
                          {inspectButton(r)}
                        </div>
                        {axis !== undefined && axis.length > 0 && (
                          <Stripe axis={axis} row={r} on={on} onPick={pickComponent} />
                        )}
                        {open && (
                          <div className="pt-2 pb-1">
                            <RecordDetail row={r} />
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </li>
          ))}
          {empty}
        </ul>
      ) : (
        <div className="min-w-0 overflow-x-auto">
          <table className="w-full min-w-[520px] border-collapse" aria-label={props.label}>
            <thead className="sticky top-0 z-[1] bg-ground">
              {table.getHeaderGroups().map((hg) => (
                <tr key={hg.id} className="border-ink border-b">
                  {hg.headers.map((h) => {
                    const sort = h.column.getIsSorted();
                    const can = h.column.getCanSort();
                    const label =
                      h.column.id === 'footprint' && axis !== undefined ? (
                        <StripeHead axis={axis} />
                      ) : (
                        names[h.column.id]
                      );
                    return (
                      <th
                        key={h.id}
                        scope="col"
                        title={colField.get(h.column.id)?.description}
                        aria-sort={
                          sort === 'asc' ? 'ascending' : sort === 'desc' ? 'descending' : undefined
                        }
                        className={`px-2 py-1.5 text-left align-bottom ${h.column.id === 'title' ? 'w-[40%]' : 'whitespace-nowrap'}`}
                      >
                        {can ? (
                          <button
                            type="button"
                            onClick={h.column.getToggleSortingHandler()}
                            className={`t-caps inline-flex items-center gap-1 hover:text-ink ${sort === false ? 'text-secondary' : 'text-ink'}`}
                          >
                            {label}
                            {sort === 'asc' && <ArrowUpIcon size={10} aria-hidden />}
                            {sort === 'desc' && <ArrowDownIcon size={10} aria-hidden />}
                          </button>
                        ) : (
                          <span className="t-caps text-secondary">{label}</span>
                        )}
                      </th>
                    );
                  })}
                  <th className="w-7" aria-label="Inspect" />
                </tr>
              ))}
            </thead>
            {groups.map((g) => (
              <tbody key={groupKey(g.value)}>
                {groupField !== undefined && (
                  <tr className="border-resting border-b bg-panel/60">
                    <td colSpan={visibleCols.length + 1} className="px-1">
                      {groupHead(g)}
                    </td>
                  </tr>
                )}
                {!folded.has(groupKey(g.value)) &&
                  g.rows.map((r) => {
                    const t = byKey.get(r.key);
                    if (t === undefined) return null;
                    const open = isOpen(r.key);
                    return [
                      <tr
                        key={r.key}
                        data-record={r.key}
                        aria-expanded={open}
                        onClick={(e) => {
                          // A reference or link inside the row goes where it points.
                          if (e.target instanceof Element && e.target.closest('a,button,input'))
                            return;
                          toggleOpen(r.key);
                        }}
                        className={`cursor-pointer border-resting border-b align-top hover:bg-selection/60 ${selected === r.key ? 'bg-selection' : ''}`}
                      >
                        {t.getVisibleCells().map((c) => (
                          <td
                            key={c.id}
                            className={`px-2 py-1.5 ${c.column.id === 'id' ? 'w-[1%] max-w-[240px]' : c.column.id === 'title' ? 'min-w-[220px]' : 'max-w-[420px]'}`}
                          >
                            {cell(r, c.column.id)}
                          </td>
                        ))}
                        <td className="py-1 pr-1">{inspectButton(r)}</td>
                      </tr>,
                      open && (
                        <tr key={`${r.key}:open`} className="border-resting border-b bg-raised">
                          <td colSpan={visibleCols.length + 1} className="px-4 py-3 pl-7">
                            <div className="max-w-[720px]">
                              <RecordDetail row={r} />
                            </div>
                          </td>
                        </tr>
                      ),
                    ];
                  })}
              </tbody>
            ))}
          </table>
          {empty}
        </div>
      )}
    </div>
  );
}

/** Keeps a draft of `value` while typing, committing it a beat after the last key. */
export function useDebounced(value: string, commit: (v: string) => void, ms = 180) {
  const [draft, setDraft] = useState(value);
  // The last value this draft committed: its echo back is not an outside change, so keys typed
  // while it landed are kept.
  const sent = useRef(value);
  useEffect(() => {
    if (value !== sent.current) {
      sent.current = value;
      setDraft(value);
    }
  }, [value]);
  useEffect(() => {
    if (draft === value) return;
    const t = setTimeout(() => {
      sent.current = draft;
      commit(draft);
    }, ms);
    return () => clearTimeout(t);
  }, [draft, value, commit, ms]);
  return [draft, setDraft] as const;
}
