// The source viewer's model, pure so it can be checked line by line: the `#L` range in the URL,
// the anchors bound into one file (whose entity, which kind, what for), the check's findings on
// it, and the rows a virtual list draws: a band before the line an anchor starts on, the line,
// and a finding after the line it flags.
import { keyOf } from '../ael/keys';
import type {
  AgentDiagnostic,
  AnchorBindingKind,
  AnchoredSymbolDto,
  AnchorPinKind,
  ResolvedAnchor,
  Rule,
  Severity,
} from '../ael/schema';

// ---------------------------------------------------------------- the `#L` range

export interface LineRange {
  start: number;
  end: number;
}

/** `L12` or `L12-L20` (a leading `#` allowed, either order); null for anything else. */
export function parseLineHash(hash: string): LineRange | null {
  const match = /^#?L([1-9]\d{0,8})(?:-L?([1-9]\d{0,8}))?$/.exec(hash);
  if (match === null) {
    return null;
  }
  const firstLine = Number(match[1]);
  const secondLine = match[2] === undefined ? firstLine : Number(match[2]);
  return { start: Math.min(firstLine, secondLine), end: Math.max(firstLine, secondLine) };
}

/** The hash for a range, without its `#`: `L12` for one line, `L12-L20` for more. */
export const lineHash = ({ start, end }: LineRange): string =>
  start === end ? `L${start}` : `L${start}-L${end}`;

/** The range a click on `line` makes: the line alone, or with Shift from `from` to it. */
export function clickRange(line: number, from: LineRange | null, shift: boolean): LineRange {
  if (!shift || from === null) {
    return { start: line, end: line };
  }
  const anchor = from.start;
  return { start: Math.min(anchor, line), end: Math.max(anchor, line) };
}

/** `range` clamped to lines `1..count`; null when it lies wholly past the end. */
export function clampRange(range: LineRange, count: number): LineRange | null {
  if (count < 1 || range.start > count) {
    return null;
  }
  return { start: Math.max(1, range.start), end: Math.min(count, range.end) };
}

// ---------------------------------------------------------------- anchors and findings

/** One entity's anchor on lines `start..end` of the file. */
export interface SourceAnchor {
  entity: string;
  kind: AnchorBindingKind;
  /** The anchored symbol (`src::pager::Pager`). */
  symbol: string;
  start: number;
  end: number;
  purpose?: string;
  /** Pinned in `.ael/ael.pins`, and as what. */
  pinned?: AnchorPinKind;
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

const byPlace = (a: SourceAnchor, b: SourceAnchor) =>
  a.start - b.start ||
  b.end - a.end ||
  a.entity.localeCompare(b.entity) ||
  a.kind.localeCompare(b.kind);

/**
 * The anchors bound into `file`: the engine's resolved anchors there (with their explicit
 * `code` or `verifier` kind), then any code symbol the edit contract anchors that they leave out.
 */
export function sourceAnchors(
  file: string,
  resolved: readonly ResolvedAnchor[],
  contract: readonly AnchoredSymbolDto[],
): SourceAnchor[] {
  const anchors = new Map<string, SourceAnchor>();
  const id = (entity: string, kind: AnchorBindingKind, symbol: string, start: number) =>
    `${entity} ${kind} ${symbol} ${start}`;
  for (const resolvedAnchor of resolved) {
    if (resolvedAnchor.file !== file) {
      continue;
    }
    const entity = keyOf(resolvedAnchor.entity);
    const key = id(
      entity,
      resolvedAnchor.kind,
      resolvedAnchor.qualified,
      resolvedAnchor.start_line,
    );
    if (anchors.has(key)) {
      continue;
    }
    anchors.set(key, {
      entity,
      kind: resolvedAnchor.kind,
      symbol: resolvedAnchor.qualified,
      start: resolvedAnchor.start_line,
      end: Math.max(resolvedAnchor.start_line, resolvedAnchor.end_line),
      purpose: resolvedAnchor.purpose ?? undefined,
      pinned: resolvedAnchor.pinned,
      dirty: resolvedAnchor.dirty,
    });
  }
  for (const anchoredSymbol of contract) {
    const [start = 0, end = start] = anchoredSymbol.lines;
    for (const entity of anchoredSymbol.entities) {
      const key = id(entity, 'code', anchoredSymbol.symbol, start);
      const purpose = anchoredSymbol.purposes?.[entity]?.join(' ');
      const existing = anchors.get(key);
      if (existing) {
        if (purpose !== undefined) {
          existing.purpose = purpose;
        }
        continue;
      }
      anchors.set(key, {
        entity,
        kind: 'code',
        symbol: anchoredSymbol.symbol,
        start,
        end: Math.max(start, end),
        purpose,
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
    .flatMap((diagnostic) =>
      diagnostic.loc === null || diagnostic.loc.file !== file
        ? []
        : [
            {
              line: diagnostic.loc.line,
              rule: diagnostic.rule,
              severity: diagnostic.severity,
              message: diagnostic.message,
              entity: diagnostic.entity === null ? undefined : keyOf(diagnostic.entity),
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
  for (const anchor of anchors) {
    if (count < 1) {
      break;
    }
    const start = pin(anchor.start);
    const list = bands.get(start) ?? [];
    list.push(anchor);
    bands.set(start, list);
    for (let lineNo = start; lineNo <= pin(anchor.end); lineNo++) {
      cover[lineNo] = Math.max(cover[lineNo] ?? 0, 1);
    }
    cover[start] = 2;
  }
  const flagged = Map.groupBy(count < 1 ? [] : findings, (f) => pin(f.line));
  const rows: SourceRow[] = [];
  const rowOf = new Int32Array(count + 1);
  for (let line = 1; line <= count; line++) {
    const band = bands.get(line);
    if (band !== undefined) {
      rows.push({ type: 'band', line, anchors: band });
    }
    rowOf[line] = rows.length;
    rows.push({ type: 'line', line });
    const found = flagged.get(line);
    if (found !== undefined) {
      rows.push({ type: 'finding', line, findings: found });
    }
  }
  return { rows, rowOf, cover };
}

/** A file's lines as the viewer shows them: a final newline does not open an empty last line. */
export function displayLines(lines: readonly string[]): readonly string[] {
  return lines.length > 1 && lines.at(-1) === '' ? lines.slice(0, -1) : lines;
}

/** The widest line in columns, a tab counting `tab` columns. */
export function widestLine(lines: readonly string[], tab = 4): number {
  let widest = 0;
  for (const line of lines) {
    let width = line.length;
    for (let i = line.indexOf('\t'); i !== -1; i = line.indexOf('\t', i + 1)) {
      width += tab - 1;
    }
    if (width > widest) {
      widest = width;
    }
  }
  return widest;
}

type KclQuote = '"' | "'" | '"""' | "'''";

/**
 * 1-based last line of the KCL declaration that starts at `startLine` (1-based): the first line at
 * whose end every bracket is closed. Brackets and `#` comments inside strings do not count.
 */
function declarationEnd(lines: readonly string[], startLine: number): number {
  let depth = 0;
  let openQuote: KclQuote | null = null;
  for (let i = startLine - 1; i < lines.length; i++) {
    const line = lines[i] ?? '';
    for (let column = 0; column < line.length; column++) {
      const ch = line[column] ?? '';
      if (openQuote !== null) {
        if (ch === '\\') {
          column++;
        } else if (line.startsWith(openQuote, column)) {
          column += openQuote.length - 1;
          openQuote = null;
        }
      } else if (ch === '"' || ch === "'") {
        const triple = ch === '"' ? '"""' : "'''";
        openQuote = line.startsWith(triple, column) ? triple : ch;
        column += openQuote.length - 1;
      } else if (ch === '#') {
        break;
      } else if ('([{'.includes(ch)) {
        depth++;
      } else if (')]}'.includes(ch)) {
        depth--;
      }
    }
    if (openQuote?.length === 1) {
      openQuote = null;
    }
    if (openQuote === null && depth <= 0) {
      return i + 1;
    }
  }
  return Math.max(startLine, Math.min(lines.length, startLine + 24));
}

/** The declaration that starts at `line`, or that line alone until the source has loaded. */
export function declarationRange(line: number, source: readonly string[] | undefined): LineRange {
  return { start: line, end: source === undefined ? line : declarationEnd(source, line) };
}
