// AEL-semantic KCL tokenizer compatible with `@pierre/highlights/core` (`ThemedToken[][]`).
// Mirrors the canonical scopes in `editors/textmate/ael.tmLanguage.json` using the Workbench's
// `--ael-*` theme tokens so Light and Dark themes adapt automatically without re-tokenizing:
//
// - Entity declarations take their 4-facet layer color (Intent, Architecture, Behavior, Reasoning)
// - `forbids` takes the coral forbid token
// - Scaffolding punctuation and `ref.<Kind>(` wrappers dim to `tertiary` so nouns and prose lead
// - Prose strings and entity IDs stay crisp `ink`
import type { ThemedToken } from '@pierre/highlights/core';
import { parseKey } from '../ael/keys';
import { isGlobPattern } from '../chrome/filePaths';

/** FontStyle bitmask matching `@pierre/highlights/core` (`1` = italic, `2` = bold). */
const ITALIC = 1;
const BOLD = 2;

const C = {
  ink: 'var(--ael-ink)',
  secondary: 'var(--ael-secondary)',
  tertiary: 'var(--ael-tertiary)',
  intent: 'var(--ael-layer-intent)',
  architecture: 'var(--ael-layer-architecture)',
  behavior: 'var(--ael-layer-behavior)',
  reasoning: 'var(--ael-layer-reasoning)',
  forbid: 'var(--ael-forbid)',
  field: 'var(--ael-field)',
  binding: 'var(--ael-binding)',
} as const;

/** Colour of `ael.<Kind>`, and of the reference `ref.<Kind>` with its id. */
const KIND_COLOR: Record<string, string> = {
  System: C.ink,
  Term: C.ink,
  Requirement: C.intent,
  Invariant: C.intent,
  Component: C.architecture,
  Extern: C.architecture,
  Interface: C.architecture,
  State: C.architecture,
  Operation: C.behavior,
  Flow: C.behavior,
  Phase: C.behavior,
  PhaseRef: C.architecture,
  Transition: C.behavior,
  Step: C.behavior,
  Regime: C.intent,
  Decision: C.reasoning,
  Tradeoff: C.reasoning,
  TradeoffSide: C.reasoning,
  Assumption: C.reasoning,
};

const CHANGE_SCHEMAS = new Set(['Change', 'Waiver']);

const KEYWORDS = new Set([
  'import',
  'as',
  'schema',
  'rule',
  'check',
  'if',
  'elif',
  'else',
  'for',
  'in',
  'not',
  'and',
  'or',
  'is',
  'lambda',
  'type',
  'all',
  'any',
  'filter',
  'map',
  'mixin',
  'protocol',
  'assert',
]);

const CONSTANTS = new Set(['True', 'False', 'None', 'Undefined']);

/** Clickable target inside an AEL `.k` line, keyed by token character offset on that line. */
export type AelLink = { kind: 'entity'; key: string } | { kind: 'file'; path: string };

/** Per-line structural hints for Level 1 AEL typesetting (100% verbatim source). */
export interface AelLineMeta {
  /** Top-level `ael.*(` or `ext.*(` declaration (gets a subtle chapter hairline). */
  blockStart: boolean;
  /** Line opens `forbids =` or names a target in its list (gets a 2 px coral left gutter bar). */
  forbid: boolean;
  /** Clickable string tokens on this line, keyed by their 0-based `ThemedToken.offset`. */
  links: ReadonlyMap<number, AelLink>;
}

type DocstringQuote = '"""' | "'''" | null;

const TOP_DECL = /^(?:ael|ext|change)\.[A-Z][A-Za-z0-9_]*(?:\(|\s*\{)/;
/** What follows a field name: `=`, `+=`, `:=`, or `|=`, but not the comparison `==`. */
const ASSIGNMENT = /^\s*(?:\+|:|\|)?=(?!=)/;
const FORBIDS_FIELD = /^\s*forbids\s*(?:\+|:|\|)?=(?!=)/;
// `ref.Component("x", reason = "…")` keeps its link: only `)` or the comma before an argument ends an id.
const REF = /\bref\.([A-Z][A-Za-z]*)\(\s*(?:"([^"]+)"|'([^']+)')(?=\s*[),])/g;
const IMPL_PATH = /\bimpl\.(File|Glob)\(\s*(?:"([^"]+)"|'([^']+)')/g;

/** Find the closing triple-quote index on `line` starting at `from`, skipping backslash escapes. */
function findDocstringClose(line: string, from: number, quote: '"""' | "'''"): number {
  for (let i = from; i < line.length; i++) {
    if (line[i] === '\\') {
      i++;
      continue;
    }
    if (line.startsWith(quote, i)) return i;
  }
  return -1;
}

/**
 * Replaces docstrings (`"""..."""` / `'''...'''`) and `#` comments with same-length spaces so
 * character offsets stay aligned with the original line while prose inside multiline strings is
 * never scanned as live refs, forbids, or brackets.
 */
function maskDocstringsAndComments(
  line: string,
  openQuote: DocstringQuote,
): { code: string; openQuote: DocstringQuote } {
  let out = '';
  let i = 0;
  let quote = openQuote;
  if (quote !== null) {
    const close = findDocstringClose(line, 0, quote);
    if (close === -1) return { code: ' '.repeat(line.length), openQuote: quote };
    out += ' '.repeat(close + 3);
    i = close + 3;
    quote = null;
  }
  while (i < line.length) {
    if (line.startsWith('"""', i) || line.startsWith("'''", i)) {
      const delim: '"""' | "'''" = line.startsWith('"""', i) ? '"""' : "'''";
      const close = findDocstringClose(line, i + 3, delim);
      if (close === -1) {
        out += ' '.repeat(line.length - i);
        return { code: out, openQuote: delim };
      }
      out += ' '.repeat(close + 3 - i);
      i = close + 3;
      continue;
    }
    const ch = line[i] as string;
    if (ch === '"' || ch === "'") {
      let j = i + 1;
      while (j < line.length) {
        if (line[j] === '\\') j += 2;
        else if (line[j] === ch) {
          j++;
          break;
        } else j++;
      }
      out += line.slice(i, j);
      i = j;
      continue;
    }
    if (ch === '#') {
      out += ' '.repeat(line.length - i);
      break;
    }
    out += ch;
    i++;
  }
  return { code: out, openQuote: quote };
}

/** Extracts clickable `ref.<Kind>("id")` and `impl.File`/`impl.Glob` targets plus line metadata. */
export function analyzeAelLines(lines: readonly string[]): AelLineMeta[] {
  let openQuote: DocstringQuote = null;
  let seenBlock = false;
  /** Open brackets of the `forbids` value that spans the current line. */
  let forbidsDepth = 0;
  return lines.map((line) => {
    const links = new Map<number, AelLink>();
    const masked = maskDocstringsAndComments(line, openQuote);
    openQuote = masked.openQuote;
    const { code } = masked;
    if (code.trim() === '') return { blockStart: false, forbid: false, links };

    for (const m of code.matchAll(REF)) {
      // An `ael.Extern` is an entity of kind `component`.
      const kind = m[1] === 'Extern' ? 'component' : m[1]?.toLowerCase();
      const id = m[2] ?? m[3];
      if (id === undefined) continue;
      const key = `${kind}.${id}`;
      // `ref.Phase` names a phase of the enclosing state, which is not an entity and has no page.
      if (parseKey(key) === null) continue;
      const quoted = m[2] !== undefined ? `"${m[2]}"` : `'${m[3]}'`;
      links.set((m.index ?? 0) + m[0].indexOf(quoted), { kind: 'entity', key });
    }

    for (const m of code.matchAll(IMPL_PATH)) {
      const targetKind = m[1];
      const path = m[2] ?? m[3];
      if (path === undefined) continue;
      // `impl.File` is always an exact file path even with `[id]` or `?`; `impl.Glob` links only
      // when it carries no glob metacharacters.
      if (targetKind === 'Glob' && isGlobPattern(path)) continue;
      const quoted = m[2] !== undefined ? `"${m[2]}"` : `'${m[3]}'`;
      const qOffset = (m.index ?? 0) + m[0].indexOf(quoted);
      links.set(qOffset, { kind: 'file', path });
    }

    const isDecl = TOP_DECL.test(code);
    const blockStart = isDecl && seenBlock;
    if (isDecl) seenBlock = true;
    const opensForbids = forbidsDepth === 0 && FORBIDS_FIELD.test(code);
    const forbid = opensForbids || (forbidsDepth > 0 && /\bref\.(?:Component|Extern)\(/.test(code));
    if (opensForbids || forbidsDepth > 0)
      forbidsDepth = Math.max(0, forbidsDepth + netBrackets(code));
    return { blockStart, forbid, links };
  });
}

/** Opening minus closing brackets in `code`, outside string literals. */
function netBrackets(code: string): number {
  let depth = 0;
  for (const m of code.matchAll(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[[({]|[\])}]/g)) {
    if ('[({'.includes(m[0])) depth++;
    else if ('])}'.includes(m[0])) depth--;
  }
  return depth;
}

/**
 * Tokenizes AEL/KCL source into `@pierre/highlights`-compatible `ThemedToken[][]`.
 * Every character of `code` is preserved verbatim in order with accurate `offset`s.
 */
export function tokenizeAel(code: string): ThemedToken[][] {
  const lines = code.split('\n');
  let openQuote: DocstringQuote = null;
  return lines.map((line) => {
    const tokens: ThemedToken[] = [];
    const push = (content: string, offset: number, color: string, fontStyle?: number) => {
      if (content.length === 0) return;
      tokens.push(
        fontStyle === undefined
          ? { content, offset, color }
          : { content, offset, color, fontStyle },
      );
    };

    let i = 0;
    if (openQuote !== null) {
      const end = findDocstringClose(line, 0, openQuote);
      if (end === -1) {
        push(line, 0, C.secondary, ITALIC);
        return tokens;
      }
      push(line.slice(0, end + 3), 0, C.secondary, ITALIC);
      openQuote = null;
      i = end + 3;
    }

    while (i < line.length) {
      const dIdx = line.indexOf('"""', i);
      const sIdx = line.indexOf("'''", i);
      const nextDoc = dIdx === -1 ? sIdx : sIdx === -1 ? dIdx : Math.min(dIdx, sIdx);
      const ch = line[i] as string;
      if (nextDoc === i) {
        const delim: '"""' | "'''" = line.startsWith('"""', i) ? '"""' : "'''";
        const close = findDocstringClose(line, i + 3, delim);
        if (close === -1) {
          push(line.slice(i), i, C.secondary, ITALIC);
          openQuote = delim;
          break;
        }
        push(line.slice(i, close + 3), i, C.secondary, ITALIC);
        i = close + 3;
        continue;
      }
      // Do not treat triple quotes inside a `#` comment or ordinary string as a docstring.
      const sliceEnd = nextDoc === -1 ? line.length : nextDoc;
      const hashAt = findCommentOrStringStart(line, i, sliceEnd);
      if (hashAt === -1) {
        tokenizeCodeSlice(line.slice(i, sliceEnd), i, push);
        i = sliceEnd;
      } else if (line[hashAt] === '#') {
        tokenizeCodeSlice(line.slice(i, hashAt), i, push);
        push(line.slice(hashAt), hashAt, C.tertiary, ITALIC);
        break;
      } else {
        // Skip ordinary quoted string verbatim before checking for docstrings again.
        const q = line[hashAt] as string;
        let j = hashAt + 1;
        while (j < line.length) {
          if (line[j] === '\\') j += 2;
          else if (line[j] === q) {
            j++;
            break;
          } else j++;
        }
        tokenizeCodeSlice(line.slice(i, j), i, push);
        i = j;
        void ch;
      }
    }
    return tokens;
  });
}

function findCommentOrStringStart(line: string, from: number, end: number): number {
  for (let i = from; i < end; i++) {
    const ch = line[i];
    if (ch === '#' || ch === '"' || ch === "'") return i;
  }
  return -1;
}

function tokenizeCodeSlice(
  slice: string,
  baseOffset: number,
  push: (content: string, offset: number, color: string, fontStyle?: number) => void,
) {
  let i = 0;
  // When we just tokenized `ref.<Kind>` before `("id")`,
  // color that quoted reference id in the target kind's 4-facet layer color.
  let pendingRefColor: string | undefined;
  let pendingRefParens = false;
  while (i < slice.length) {
    const ch = slice[i] as string;

    // Whitespace
    if (ch === ' ' || ch === '\t') {
      let j = i + 1;
      while (j < slice.length && (slice[j] === ' ' || slice[j] === '\t')) j++;
      push(slice.slice(i, j), baseOffset + i, C.ink);
      i = j;
      continue;
    }

    // Comment
    if (ch === '#') {
      push(slice.slice(i), baseOffset + i, C.tertiary, ITALIC);
      break;
    }

    // Quoted string: layer-colored for `ref.<Kind>("id")` / `ref.<Kind>('id')`, crisp `ink` otherwise.
    if (ch === '"' || ch === "'") {
      let j = i + 1;
      while (j < slice.length) {
        if (slice[j] === '\\') {
          j += 2;
        } else if (slice[j] === ch) {
          j++;
          break;
        } else {
          j++;
        }
      }
      if (pendingRefColor !== undefined && pendingRefParens) {
        push(slice.slice(i, j), baseOffset + i, pendingRefColor, BOLD);
        pendingRefColor = undefined;
        pendingRefParens = false;
      } else {
        push(slice.slice(i, j), baseOffset + i, C.ink);
      }
      i = j;
      continue;
    }

    // Scaffolding punctuation — dimmed to `tertiary`
    if ('{}[]()=,:'.includes(ch)) {
      if (ch === '(' && pendingRefColor !== undefined) {
        pendingRefParens = true;
      } else if (ch !== '(') {
        pendingRefColor = undefined;
        pendingRefParens = false;
      }
      push(ch, baseOffset + i, C.tertiary);
      i++;
      continue;
    }

    // Numbers
    if (ch >= '0' && ch <= '9') {
      pendingRefColor = undefined;
      pendingRefParens = false;
      let j = i + 1;
      while (
        j < slice.length &&
        (((slice[j] as string) >= '0' && (slice[j] as string) <= '9') || slice[j] === '.')
      ) {
        j++;
      }
      push(slice.slice(i, j), baseOffset + i, C.architecture);
      i = j;
      continue;
    }

    // Qualified names & identifiers (`ael.Component`, `ref.Component`, `impl.Bind`, fields)
    if ((ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || ch === '_') {
      pendingRefColor = undefined;
      pendingRefParens = false;
      const rest = slice.slice(i);

      // `ael.<Kind>`
      const aelMatch = /^(ael)(\.)([A-Za-z_][A-Za-z0-9_]*)/.exec(rest);
      if (aelMatch !== null) {
        const ns = aelMatch[1] as string;
        const name = aelMatch[3] as string;
        push(ns, baseOffset + i, C.tertiary);
        push('.', baseOffset + i + ns.length, C.tertiary);
        const nameOff = baseOffset + i + ns.length + 1;
        if (KIND_COLOR[name] !== undefined) {
          push(name, nameOff, KIND_COLOR[name] as string, BOLD);
        } else {
          push(name, nameOff, C.secondary);
        }
        i += aelMatch[0].length;
        continue;
      }

      // `change.<Schema>` (`change.Change`, `change.Waiver`)
      const changeMatch = /^(change)(\.)([A-Za-z_][A-Za-z0-9_]*)/.exec(rest);
      if (changeMatch !== null) {
        const ns = changeMatch[1] as string;
        const name = changeMatch[3] as string;
        push(ns, baseOffset + i, C.tertiary);
        push('.', baseOffset + i + ns.length, C.tertiary);
        const nameOff = baseOffset + i + ns.length + 1;
        if (CHANGE_SCHEMAS.has(name)) {
          push(name, nameOff, C.ink, name === 'Change' ? BOLD : undefined);
        } else {
          push(name, nameOff, C.secondary);
        }
        i += changeMatch[0].length;
        continue;
      }

      // `impl.<Schema>` (`impl.Bind`, `impl.Glob`, `impl.Symbol`, `impl.File`, `impl.Package`, `impl.Gap`)
      const implMatch = /^(impl)(\.)([A-Za-z_][A-Za-z0-9_]*)/.exec(rest);
      if (implMatch !== null) {
        const ns = implMatch[1] as string;
        const name = implMatch[3] as string;
        push(ns, baseOffset + i, C.binding);
        push('.', baseOffset + i + ns.length, C.tertiary);
        push(name, baseOffset + i + ns.length + 1, C.binding, name === 'Bind' ? BOLD : undefined);
        i += implMatch[0].length;
        continue;
      }

      // `security.Bind`, the binding of an optional pack
      const packBind = /^([a-z_]+)(\.)(Bind)\b/.exec(rest);
      if (packBind !== null) {
        const pack = packBind[1] as string;
        push(pack, baseOffset + i, C.binding);
        push('.', baseOffset + i + pack.length, C.tertiary);
        push('Bind', baseOffset + i + pack.length + 1, C.binding, BOLD);
        i += packBind[0].length;
        continue;
      }

      // `ext.<Subtype>`
      const extMatch = /^(ext)(\.)([A-Za-z_][A-Za-z0-9_]*)/.exec(rest);
      if (extMatch !== null) {
        const ns = extMatch[1] as string;
        const name = extMatch[3] as string;
        push(ns, baseOffset + i, C.tertiary);
        push('.', baseOffset + i + ns.length, C.tertiary);
        push(name, baseOffset + i + ns.length + 1, C.architecture, BOLD);
        i += extMatch[0].length;
        continue;
      }

      // `ref.<Kind>`: dim `ref.`, highlight the `<Kind>` class name in its facet colour,
      // and colour the following quoted id in the same facet colour (bold).
      const refMatch = /^(ref)(\.)([A-Za-z_]+)/.exec(rest);
      if (refMatch !== null) {
        const refKind = refMatch[3] as string;
        const color = KIND_COLOR[refKind];
        pendingRefColor = color;
        push('ref', baseOffset + i, C.tertiary);
        push('.', baseOffset + i + 3, C.tertiary);
        push(refKind, baseOffset + i + 4, color ?? C.secondary);
        i += refMatch[0].length;
        continue;
      }

      const wordMatch = /^[A-Za-z_][A-Za-z0-9_]*/.exec(rest);
      const word = wordMatch?.[0] ?? ch;
      const after = slice.slice(i + word.length);
      if (KEYWORDS.has(word)) {
        push(word, baseOffset + i, C.secondary, BOLD);
      } else if (CONSTANTS.has(word)) {
        push(word, baseOffset + i, C.architecture);
      } else if (word === 'forbids' && ASSIGNMENT.test(after)) {
        push(word, baseOffset + i, C.forbid, BOLD);
      } else if (ASSIGNMENT.test(after)) {
        // Dedicated schema field key color (`title`, `parent`, `statement`, `uses`, `purpose`, ...)
        push(word, baseOffset + i, C.field);
      } else {
        push(word, baseOffset + i, C.secondary);
      }
      i += word.length;
      continue;
    }

    if (ch === '.') {
      pendingRefColor = undefined;
      pendingRefParens = false;
      push('.', baseOffset + i, C.tertiary);
      i++;
      continue;
    }

    pendingRefColor = undefined;
    pendingRefParens = false;
    push(ch, baseOffset + i, C.tertiary);
    i++;
  }
}

/**
 * Computes structural soft-break points for long single-line KCL constructs (inline `{ field = … }`
 * structs such as `ael.Transition { … }` and `ael.Step { … }`, long `[ref…(…), ref…(…)]` arrays,
 * and the arguments of one `ref.Component(…)`) when soft-wrap is enabled. Preserves 100% verbatim source tokens
 * and exact 1-based file line numbers while breaking at semantic boundaries instead of mid-word.
 *
 * Returns a map of `tokenIndex -> visualIndentCh` for tokens that should begin on a fresh visual
 * sub-line (dropping any leading whitespace token right before them).
 */
const STRUCTURAL_WRAP_MIN = 88;
const CLAUSE_FIELDS = new Set([
  'via',
  'condition',
  'purpose',
  'per',
  'reason',
  'on_error',
  'action',
  'description',
  'statement',
]);

/** Leading ASCII space count of `text` (for clean hanging-indent soft wraps). */
export function leadingSpaces(text: string): number {
  let n = 0;
  while (n < text.length && text[n] === ' ') n++;
  return n;
}

/** Index of the `}` that closes the `{` at `open`, or `-1` if `open` is `-1` or nothing closes it. */
function matchingBrace(tokens: readonly ThemedToken[], open: number): number {
  let depth = 0;
  for (let i = Math.max(open, 0); i < tokens.length; i++) {
    const c = tokens[i]?.content;
    if (c === '{') depth++;
    else if (c === '}' && --depth === 0) return i;
  }
  return -1;
}

export function structuralBreaks(
  tokens: readonly ThemedToken[] | undefined,
  line: string,
): ReadonlyMap<number, number> | undefined {
  if (tokens === undefined || line.length < STRUCTURAL_WRAP_MIN) return undefined;
  const baseIndent = leadingSpaces(line);
  const nextNonSpace = (from: number): number => {
    let k = from;
    while (k < tokens.length && /^\s+$/.test(tokens[k]?.content ?? '')) k++;
    return k;
  };
  const breaks = new Map<number, number>();

  // Case 1: Inline `{ ... }` struct on one line (`ael.Transition { ... }`, `ael.Step { ... }`).
  // The braces must be one pair: a list of anchors such as `impl.File("a") { ... }` has several.
  const openBrace = tokens.findIndex((t) => t.content === '{');
  const closeBrace = tokens.findLastIndex((t) => t.content === '}');
  if (closeBrace > openBrace + 1 && matchingBrace(tokens, openBrace) === closeBrace) {
    const firstInner = nextNonSpace(openBrace + 1);
    if (firstInner < closeBrace) {
      const innerIndent = Math.min(24, baseIndent + 4);
      breaks.set(firstInner, innerIndent);
      let depth = 0;
      for (let i = firstInner; i < closeBrace; i++) {
        const c = tokens[i]?.content;
        if (c === '[' || c === '(' || c === '{') depth++;
        else if (c === ']' || c === ')' || c === '}') depth--;
        else if (c === ',' && depth === 0) {
          const after = nextNonSpace(i + 1);
          const word = tokens[after]?.content;
          if (word !== undefined && CLAUSE_FIELDS.has(word)) {
            breaks.set(after, innerIndent);
          }
        }
      }
      breaks.set(closeBrace, Math.min(20, baseIndent));
      return breaks;
    }
  }

  // Case 2: Long inline list of 2+ `ref.*` or `impl.*` items (`satisfies = [ref..., ref..., ref...]`).
  const openBracket = tokens.findIndex((t) => t.content === '[');
  const closeBracket = tokens.findLastIndex((t) => t.content === ']');
  if (openBracket !== -1 && closeBracket > openBracket + 1) {
    let depth = 0;
    const isItem = (at: number) => ['ref', 'impl'].includes(tokens[at]?.content ?? '');
    const itemStarts: number[] = [];
    const first = nextNonSpace(openBracket + 1);
    if (first < closeBracket && isItem(first)) itemStarts.push(first);
    for (let i = first; i < closeBracket; i++) {
      const c = tokens[i]?.content;
      if (c === '(' || c === '[' || c === '{') depth++;
      else if (c === ')' || c === ']' || c === '}') depth--;
      else if (c === ',' && depth === 0) {
        const after = nextNonSpace(i + 1);
        if (after < closeBracket && isItem(after)) itemStarts.push(after);
      }
    }
    if (itemStarts.length >= 2) {
      const innerIndent = Math.min(24, baseIndent + 4);
      for (const idx of itemStarts) breaks.set(idx, innerIndent);
      breaks.set(closeBracket, Math.min(20, baseIndent));
      return breaks;
    }
  }

  // Case 3: One reference with arguments (`ref.Component("ui", reason = "...")`).
  const openParen = tokens.findIndex((t) => t.content === '(');
  if (openParen !== -1 && tokens.some((t) => t.content === 'ref')) {
    let depth = 0;
    for (let i = openParen; i < tokens.length; i++) {
      const c = tokens[i]?.content;
      if (c === '(') depth++;
      else if (c === ')' && --depth === 0) break;
      else if (c === ',' && depth === 1) {
        const after = nextNonSpace(i + 1);
        const word = tokens[after]?.content;
        if (word !== undefined && CLAUSE_FIELDS.has(word)) {
          breaks.set(after, Math.min(24, baseIndent + 4));
        }
      }
    }
  }
  return breaks.size > 0 ? breaks : undefined;
}
