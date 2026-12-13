// The source viewer's model, pure so it can be checked line by line: the `#L` range in the URL,
// the anchors bound into one file (whose entity, which kind, what for), the check's findings on
// it, and the rows a virtual list draws: a band before the line an anchor starts on, the line,
// and a finding after the line it flags.
import { keyOf } from '../ael/keys';
import type {
  AgentDiagnostic,
  AnchoredSymbolDto,
  AnchorLockKind,
  ResolvedAnchor,
  Rule,
  Severity,
  ShowEntityDetail,
} from '../ael/schema';

// ---------------------------------------------------------------- the `#L` range

export interface LineRange {
  start: number;
  end: number;
}

/** `L12` or `L12-L20` (a leading `#` allowed, either order); null for anything else. */
export function parseLineHash(hash: string): LineRange | null {
  const m = /^#?L([1-9]\d{0,8})(?:-L?([1-9]\d{0,8}))?$/.exec(hash);
  if (m === null) return null;
  const a = Number(m[1]);
  const b = m[2] === undefined ? a : Number(m[2]);
  return { start: Math.min(a, b), end: Math.max(a, b) };
}

/** The hash for a range, without its `#`: `L12` for one line, `L12-L20` for more. */
export const lineHash = ({ start, end }: LineRange): string =>
  start === end ? `L${start}` : `L${start}-L${end}`;

/** The range a click on `line` makes: the line alone, or with Shift from `from` to it. */
export function clickRange(line: number, from: LineRange | null, shift: boolean): LineRange {
  if (!shift || from === null) return { start: line, end: line };
  const anchor = from.start;
  return { start: Math.min(anchor, line), end: Math.max(anchor, line) };
}

/** `range` clamped to lines `1..count`; null when it lies wholly past the end. */
export function clampRange(range: LineRange, count: number): LineRange | null {
  if (count < 1 || range.start > count) return null;
  return { start: Math.max(1, range.start), end: Math.min(count, range.end) };
}

// ---------------------------------------------------------------- anchors and findings

/** How an anchor reads in the source view: bound code, a verifier, or a label. */
type AnchorKind = 'code' | 'verifier' | 'label';

/** One entity's anchor on lines `start..end` of the file. */
export interface SourceAnchor {
  entity: string;
  kind: AnchorKind;
  /** The anchored symbol (`src::pager::Pager`) or label (`@ael-label tag`). */
  symbol: string;
  start: number;
  end: number;
  purpose?: string;
  /** Locked in `.ael/ael.lock`, and as what. */
  locked?: AnchorLockKind;
  /** Modified against HEAD. */
  dirty: boolean;
}

export interface SourceFinding {
  line: number;
  rule: Rule;
  severity: Severity;
  message: string;
  entity?: string;
}

const LABEL = '@ael-label ';

/** The symbol name an anchor string ends with: `src/pager.c#Pager` names `Pager`. */
const anchorName = (anchor: string): string => anchor.slice(anchor.lastIndexOf('#') + 1);

/** Whether `entity` binds `name` in `file` as a verifier (`impl.Bind.verified_by`), not as code. */
function bindsVerifier(
  detail: Pick<ShowEntityDetail, 'impl_binding'> | undefined,
  file: string,
  name: string,
): boolean {
  return (detail?.impl_binding?.verified_by ?? []).some(
    (c) =>
      (c.kind === 'symbol' &&
        (c.name === name || c.name.endsWith(`::${name}`)) &&
        (c.file === undefined || c.file === file)) ||
      (c.kind === 'label' && name === `${LABEL}${c.tag}`),
  );
}

const byPlace = (a: SourceAnchor, b: SourceAnchor) =>
  a.start - b.start || b.end - a.end || a.entity.localeCompare(b.entity);

/**
 * The anchors bound into `file`: the engine's resolved anchors there, then any symbol the edit
 * contract anchors that they leave out (one per entity). A label anchor is a `label`; a lock, or
 * a binding under `verified_by`, makes a `verifier`; everything else is `code`.
 */
export function sourceAnchors(
  file: string,
  resolved: readonly ResolvedAnchor[],
  contract: readonly AnchoredSymbolDto[],
  detailOf: (key: string) => Pick<ShowEntityDetail, 'impl_binding'> | undefined,
): SourceAnchor[] {
  const anchors = new Map<string, SourceAnchor>();
  const id = (entity: string, symbol: string, start: number) => `${entity} ${symbol} ${start}`;
  for (const a of resolved) {
    if (a.file !== file) continue;
    const entity = keyOf(a.entity);
    const label = a.qualified.startsWith(LABEL) || a.anchor.startsWith(LABEL);
    const name = label ? a.qualified : anchorName(a.anchor);
    const kind: AnchorKind = label
      ? 'label'
      : a.locked === 'verifier' || bindsVerifier(detailOf(entity), file, name)
        ? 'verifier'
        : 'code';
    const key = id(entity, a.qualified, a.start_line);
    if (anchors.has(key)) continue;
    anchors.set(key, {
      entity,
      kind,
      symbol: a.qualified,
      start: a.start_line,
      end: Math.max(a.start_line, a.end_line),
      purpose: a.purpose ?? undefined,
      locked: a.locked,
      dirty: a.dirty,
    });
  }
  for (const s of contract) {
    const [start = 0, end = start] = s.lines;
    const name = s.symbol.slice(s.symbol.lastIndexOf('::') + 2);
    for (const entity of s.entities) {
      const key = id(entity, s.symbol, start);
      const purposes = s.purposes?.[entity];
      const existing = anchors.get(key);
      if (existing) {
        if (existing.kind === 'code' && purposes) existing.purpose = purposes.join(' ');
        continue;
      }
      anchors.set(key, {
        entity,
        kind: bindsVerifier(detailOf(entity), file, name) ? 'verifier' : 'code',
        symbol: s.symbol,
        start,
        end: Math.max(start, end),
        purpose: s.purposes ? purposes?.join(' ') : (s.purpose ?? undefined),
        dirty: false,
      });
    }
  }
  return [...anchors.values()].filter((a) => a.start >= 1).sort(byPlace);
}

/** The check's findings located in `file`, in line order. */
export function sourceFindings(
  file: string,
  diagnostics: readonly Pick<AgentDiagnostic, 'loc' | 'rule' | 'severity' | 'message' | 'entity'>[],
): SourceFinding[] {
  return diagnostics
    .flatMap((d) =>
      d.loc === null || d.loc.file !== file
        ? []
        : [
            {
              line: d.loc.line,
              rule: d.rule,
              severity: d.severity,
              message: d.message,
              entity: d.entity === null ? undefined : keyOf(d.entity),
            },
          ],
    )
    .sort((a, b) => a.line - b.line);
}

// ---------------------------------------------------------------- rows

export type SourceRow =
  | { type: 'band'; line: number; anchors: SourceAnchor[] }
  | { type: 'line'; line: number }
  | { type: 'finding'; line: number; findings: SourceFinding[] };

interface SourceRows {
  rows: SourceRow[];
  /** `rowOf[n]`: the index of line `n`'s row (1-based; `rowOf[0]` unused). */
  rowOf: Int32Array;
  /**
   * `cover[n]`: how line `n` sits in the anchors' extent: 0 outside every one, 1 inside, 2 the
   * first line of one.
   */
  cover: Uint8Array;
}

/**
 * The rows for `count` lines: a band before the line one or more anchors start on (anchors that
 * share it share the band), each line, then a row of findings after a line they flag. Anchors
 * and findings outside `1..count` are pinned to the nearest line.
 */
export function sourceRows(
  count: number,
  anchors: readonly SourceAnchor[],
  findings: readonly SourceFinding[],
): SourceRows {
  const pin = (line: number) => Math.min(Math.max(1, line), Math.max(1, count));
  const bands = new Map<number, SourceAnchor[]>();
  const cover = new Uint8Array(count + 1);
  for (const a of anchors) {
    if (count < 1) break;
    const start = pin(a.start);
    const list = bands.get(start) ?? [];
    list.push(a);
    bands.set(start, list);
    for (let n = start; n <= pin(a.end); n++) cover[n] = Math.max(cover[n] ?? 0, 1);
    cover[start] = 2;
  }
  const flagged = Map.groupBy(count < 1 ? [] : findings, (f) => pin(f.line));
  const rows: SourceRow[] = [];
  const rowOf = new Int32Array(count + 1);
  for (let line = 1; line <= count; line++) {
    const band = bands.get(line);
    if (band !== undefined) rows.push({ type: 'band', line, anchors: band });
    rowOf[line] = rows.length;
    rows.push({ type: 'line', line });
    const found = flagged.get(line);
    if (found !== undefined) rows.push({ type: 'finding', line, findings: found });
  }
  return { rows, rowOf, cover };
}

/** A file's lines as the viewer shows them: a final newline does not open an empty last line. */
export function displayLines(lines: readonly string[]): readonly string[] {
  return lines.length > 1 && lines[lines.length - 1] === '' ? lines.slice(0, -1) : lines;
}

/** The widest line in columns, a tab counting `tab` columns. */
export function widestLine(lines: readonly string[], tab = 4): number {
  let widest = 0;
  for (const line of lines) {
    let width = line.length;
    for (let i = line.indexOf('\t'); i !== -1; i = line.indexOf('\t', i + 1)) width += tab - 1;
    if (width > widest) widest = width;
  }
  return widest;
}
