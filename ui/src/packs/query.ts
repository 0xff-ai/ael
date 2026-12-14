// A pack table's query: `key=value` terms and free text, ANDed. `status=ready,in_progress` is
// either value; `priority!=p3` excludes one; a bare word matches the id, title, statement or any
// value; quotes keep spaces in one term. Facets are the same terms, chosen from a menu.

import { PHASE_ORDER, phaseOf, rankNumber } from './conventions';
import { cellText, type FieldInfo, type Pack, type PackRow } from './model';

export type Term =
  | { type: 'field'; field: string; values: readonly string[]; negate: boolean }
  | { type: 'text'; text: string; negate: boolean };

/** Splits on spaces outside quotes. */
function tokens(input: string): string[] {
  const out: string[] = [];
  let cur = '';
  let quoted = false;
  for (const ch of input) {
    if (ch === '"') quoted = !quoted;
    else if (/\s/.test(ch) && !quoted) {
      if (cur !== '') out.push(cur);
      cur = '';
    } else cur += ch;
  }
  if (cur !== '') out.push(cur);
  return out;
}

export function parseQuery(input: string): Term[] {
  return tokens(input).flatMap((tok): Term[] => {
    const m = /^([A-Za-z_][\w.]*)(!=|=|:)(.*)$/.exec(tok);
    if (m !== null) {
      const [, field = '', op, rest = ''] = m;
      const values = rest
        .split(',')
        .map((v) => v.trim())
        .filter((v) => v !== '');
      if (values.length === 0) return [];
      return [{ type: 'field', field, values, negate: op === '!=' }];
    }
    const negate = tok.startsWith('-') && tok.length > 1;
    const text = (negate ? tok.slice(1) : tok).toLowerCase();
    return [{ type: 'text', text, negate }];
  });
}

/** The query `terms` say, written back: what the query bar shows after a facet changes. */
export function formatQuery(terms: readonly Term[]): string {
  const q = (s: string) => (/[\s"]/.test(s) ? `"${s.replaceAll('"', '')}"` : s);
  return terms
    .map((t) =>
      t.type === 'field'
        ? `${t.field}${t.negate ? '!=' : '='}${t.values.map(q).join(',')}`
        : `${t.negate ? '-' : ''}${q(t.text)}`,
    )
    .join(' ');
}

/** The query with `field`'s positive term set to `values` (removed when empty). */
export function withFacet(input: string, field: string, values: readonly string[]): string {
  const terms = parseQuery(input).filter(
    (t) => !(t.type === 'field' && t.field === field && !t.negate),
  );
  if (values.length > 0) terms.push({ type: 'field', field, values, negate: false });
  return formatQuery(terms);
}

/** The values `field`'s positive term selects. */
export function facetOf(input: string, field: string): readonly string[] {
  const t = parseQuery(input).find((x) => x.type === 'field' && x.field === field && !x.negate);
  return t?.type === 'field' ? t.values : [];
}

/** A field value matches a term value: exact, else (for refs) by the id after the kind. */
const same = (cell: string, want: string): boolean => {
  const c = cell.toLowerCase();
  const w = want.toLowerCase();
  return c === w || c.endsWith(`.${w}`) || c.endsWith(`::${w}`);
};

function haystack(row: PackRow): string {
  return [
    row.id,
    row.title,
    row.statement ?? '',
    row.schema,
    ...Object.values(row.values).flatMap((v) => (Array.isArray(v) ? v : [String(v)])),
    ...row.refs.flatMap((r) => r.keys),
  ]
    .join('\n')
    .toLowerCase();
}

export function matches(row: PackRow, terms: readonly Term[]): boolean {
  return terms.every((t) => {
    if (t.type === 'text') return haystack(row).includes(t.text) !== t.negate;
    const cells = cellText(row, t.field);
    const hit = cells.some((c) => t.values.some((v) => same(c, v)));
    return hit !== t.negate;
  });
}

export interface Filter {
  query: string;
  /** A view preset's rows: only these, when set. */
  view?: ReadonlySet<string>;
}

export function filterRows(rows: readonly PackRow[], filter: Filter): PackRow[] {
  const terms = parseQuery(filter.query);
  return rows.filter(
    (r) => (filter.view === undefined || filter.view.has(r.key)) && matches(r, terms),
  );
}

const lifecycleIndex = (info: FieldInfo | undefined, value: string): number =>
  PHASE_ORDER.indexOf(phaseOf(value)) * 1000 + (info?.values.indexOf(value) ?? 0);

/**
 * Sorting `field`: an enum in its reading order (rank by number, lifecycle by phase), numbers
 * numerically, the rest as text. Missing values sort last.
 */
export function comparator(pack: Pack, field: string): (a: PackRow, b: PackRow) => number {
  const info: FieldInfo | undefined = pack.fields.find((f) => f.name === field);
  const first = (r: PackRow) => cellText(r, field)[0];
  const rank = (v: string): number => {
    if (field === pack.rank) return rankNumber(v);
    if (field === pack.lifecycle) return lifecycleIndex(info, v);
    if (info?.type === 'enum') return info.values.indexOf(v);
    if (info?.type === 'number') return Number(v);
    return Number.NaN;
  };
  return (a, b) => {
    const x = first(a);
    const y = first(b);
    if (x === undefined || y === undefined) return x === y ? 0 : x === undefined ? 1 : -1;
    const rx = rank(x);
    const ry = rank(y);
    if (!Number.isNaN(rx) && !Number.isNaN(ry) && rx !== ry) return rx - ry;
    return x.localeCompare(y, undefined, { numeric: true });
  };
}

/** The pack's default order: lifecycle phase, then rank, then id. */
export function defaultOrder(pack: Pack): (a: PackRow, b: PackRow) => number {
  const life = pack.lifecycle === undefined ? undefined : comparator(pack, pack.lifecycle);
  const rank = pack.rank === undefined ? undefined : comparator(pack, pack.rank);
  return (a, b) => life?.(a, b) || rank?.(a, b) || a.id.localeCompare(b.id);
}

/** Facet fields: the enums, populated lists and record links, the lifecycle and rank first. */
export function facetFields(pack: Pack): FieldInfo[] {
  const lead = [pack.lifecycle, pack.rank];
  return pack.fields
    .filter(
      (f) =>
        (f.type === 'enum' && f.values.length > 0) ||
        (f.type === 'link' && f.set > 0) ||
        (f.type === 'list' && f.values.length > 0 && f.values.length <= 24),
    )
    .sort((a, b) => {
      const ia = lead.indexOf(a.name);
      const ib = lead.indexOf(b.name);
      return (ia < 0 ? 9 : ia) - (ib < 0 ? 9 : ib);
    });
}

/** The values a facet offers: an enum's in order, else those the rows carry. */
export function facetValues(pack: Pack, field: string): string[] {
  const info = pack.fields.find((f) => f.name === field);
  if (info !== undefined && info.values.length > 0) return [...info.values];
  return [...new Set(pack.rows.flatMap((r) => cellText(r, field)))].sort();
}

export interface RowGroup {
  /** The value the rows share: a record link's row key, an enum value; undefined for none. */
  value?: string;
  rows: PackRow[];
}

/** Fields a pack's rows can group by: enums, record links and references, the schema. */
export function groupFields(pack: Pack): string[] {
  const own = pack.fields
    .filter((f) => f.type === 'enum' || f.type === 'link' || f.type === 'ref')
    .map((f) => f.name);
  return [...own, ...(pack.schemas.length > 1 ? ['schema'] : [])];
}

/**
 * `rows` (already in the reader's order) split by `field`'s first value, the order within each
 * group kept. Groups follow the field's own order: an enum's, a linked record's place in its pack,
 * else by name; rows without a value come last.
 */
export function groupRows(pack: Pack, rows: readonly PackRow[], field: string): RowGroup[] {
  const info = pack.fields.find((f) => f.name === field);
  const firstOf = (r: PackRow): string | undefined => {
    if (info?.type === 'link') return r.links.find((l) => l.field === field)?.rows[0];
    return cellText(r, field)[0];
  };
  const groups = new Map<string | undefined, PackRow[]>();
  for (const r of rows) {
    const v = firstOf(r);
    groups.set(v, [...(groups.get(v) ?? []), r]);
  }
  const place = (v: string): number => {
    if (info?.type === 'link') {
      const i = pack.rows.findIndex((r) => r.key === v);
      return i < 0 ? Number.MAX_SAFE_INTEGER - 1 : i;
    }
    if (info !== undefined && info.values.length > 0) {
      if (field === pack.lifecycle) return lifecycleIndex(info, v);
      const i = info.values.indexOf(v);
      return i < 0 ? Number.MAX_SAFE_INTEGER - 1 : i;
    }
    return Number.NaN;
  };
  return [...groups]
    .map(([value, rs]) => ({ ...(value === undefined ? {} : { value }), rows: rs }))
    .sort((a, b) => {
      if (a.value === undefined || b.value === undefined) return a.value === undefined ? 1 : -1;
      const pa = place(a.value);
      const pb = place(b.value);
      if (!Number.isNaN(pa) && !Number.isNaN(pb) && pa !== pb) return pa - pb;
      return a.value.localeCompare(b.value);
    });
}
