// AEL-semantic KCL highlighter powered directly by `editors/textmate/ael.tmLanguage.json` via
// `@shikijs/primitive` + `@shikijs/engine-javascript`. One canonical TextMate grammar serves both
// editors and the Workbench, styled with `--ael-*` CSS variables so Light and Dark themes adapt
// without re-tokenizing.
import type { ThemedToken } from '@pierre/highlights/core';
import { createJavaScriptRegexEngine } from '@shikijs/engine-javascript';
import type { LanguageRegistration, ThemeRegistration } from '@shikijs/primitive';
import { codeToTokensBase, createShikiPrimitive } from '@shikijs/primitive';
import aelGrammar from '../../../editors/textmate/ael.tmLanguage.json';
import { parseKey } from '../ael/keys';
import { isGlobPattern } from '../ael/paths';

const AEL_COLOR_VARS = {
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

const AEL_THEME: ThemeRegistration = {
  name: 'ael',
  type: 'light',
  fg: AEL_COLOR_VARS.secondary,
  bg: 'var(--ael-ground)',
  settings: [
    {
      scope: 'comment.line.number-sign.ael',
      settings: { foreground: AEL_COLOR_VARS.tertiary, fontStyle: 'italic' },
    },
    {
      scope: [
        'string.quoted.docstring.multi.ael',
        'string.quoted.docstring.multi.ael constant.character.escape.ael',
      ],
      settings: { foreground: AEL_COLOR_VARS.secondary, fontStyle: 'italic' },
    },
    {
      scope: 'keyword.control.ael',
      settings: { foreground: AEL_COLOR_VARS.secondary, fontStyle: 'bold' },
    },
    {
      scope: 'keyword.control.forbid.ael',
      settings: { foreground: AEL_COLOR_VARS.forbid, fontStyle: 'bold' },
    },
    {
      scope: ['support.namespace.ael', 'punctuation.accessor.ael', 'punctuation.separator.ael'],
      settings: { foreground: AEL_COLOR_VARS.tertiary },
    },
    {
      scope: ['support.namespace.bind.ael', 'entity.name.type.anchor.ael'],
      settings: { foreground: AEL_COLOR_VARS.binding },
    },
    {
      scope: 'entity.name.type.bind.ael',
      settings: { foreground: AEL_COLOR_VARS.binding, fontStyle: 'bold' },
    },
    {
      scope: ['entity.name.type.context.ael', 'entity.name.type.change.ael'],
      settings: { foreground: AEL_COLOR_VARS.ink, fontStyle: 'bold' },
    },
    {
      scope: 'entity.name.type.intent.ael',
      settings: { foreground: AEL_COLOR_VARS.intent, fontStyle: 'bold' },
    },
    {
      scope: ['entity.name.type.architecture.ael', 'entity.name.type.extension.ael'],
      settings: { foreground: AEL_COLOR_VARS.architecture, fontStyle: 'bold' },
    },
    {
      scope: 'entity.name.type.behavior.ael',
      settings: { foreground: AEL_COLOR_VARS.behavior, fontStyle: 'bold' },
    },
    {
      scope: 'entity.name.type.reasoning.ael',
      settings: { foreground: AEL_COLOR_VARS.reasoning, fontStyle: 'bold' },
    },
    { scope: 'entity.name.type.ref.intent.ael', settings: { foreground: AEL_COLOR_VARS.intent } },
    {
      scope: 'entity.name.type.ref.architecture.ael',
      settings: { foreground: AEL_COLOR_VARS.architecture },
    },
    {
      scope: 'entity.name.type.ref.behavior.ael',
      settings: { foreground: AEL_COLOR_VARS.behavior },
    },
    {
      scope: 'entity.name.type.ref.reasoning.ael',
      settings: { foreground: AEL_COLOR_VARS.reasoning },
    },
    {
      scope: 'variable.other.ref.intent.ael',
      settings: { foreground: AEL_COLOR_VARS.intent, fontStyle: 'bold' },
    },
    {
      scope: 'variable.other.ref.architecture.ael',
      settings: { foreground: AEL_COLOR_VARS.architecture, fontStyle: 'bold' },
    },
    {
      scope: 'variable.other.ref.behavior.ael',
      settings: { foreground: AEL_COLOR_VARS.behavior, fontStyle: 'bold' },
    },
    {
      scope: 'variable.other.ref.reasoning.ael',
      settings: { foreground: AEL_COLOR_VARS.reasoning, fontStyle: 'bold' },
    },
    { scope: 'variable.other.property.ael', settings: { foreground: AEL_COLOR_VARS.field } },
    {
      scope: ['string.quoted.double.ael', 'string.quoted.single.ael'],
      settings: { foreground: AEL_COLOR_VARS.ink },
    },
    {
      scope: ['constant.language.ael', 'constant.numeric.ael'],
      settings: { foreground: AEL_COLOR_VARS.architecture },
    },
  ],
};

const aelShiki = createShikiPrimitive({
  themes: [AEL_THEME],
  langs: [{ ...(aelGrammar as unknown as LanguageRegistration), name: 'ael' }],
  engine: createJavaScriptRegexEngine(),
});

/** Clickable target inside an AEL `.k` line, keyed by token character offset on that line. */
export type AelLink = { kind: 'entity'; key: string } | { kind: 'file'; path: string };

/** Per-line structural hints for Level 1 AEL typesetting (100% verbatim source). */
export interface AelLineMeta {
  /** Top-level `ael.*`, `ext.*` or `change.*` declaration (gets a subtle chapter hairline). */
  blockStart: boolean;
  /** Line opens `forbids =` or names a target in its list (gets a 2 px coral left gutter bar). */
  forbid: boolean;
  /** Clickable string tokens on this line, keyed by their 0-based `ThemedToken.offset`. */
  links: ReadonlyMap<number, AelLink>;
}

const ITALIC_FONT_STYLE = 1;
const TOP_DECL = /^(?:ael|ext|change)\.[A-Z][A-Za-z0-9_]*(?:\(|\s*\{)/;
const FORBIDS_FIELD = /^\s*forbids\s*(?:\+|:|\|)?=(?!=)/;
// `ref.Component("x", reason = "…")` keeps its link: only `)` or the comma before an argument ends an id.
const REF = /\bref\.([A-Z][A-Za-z]*)\(\s*("[^"]+"|'[^']+')(?=\s*[),])/g;
const IMPL_PATH = /\bimpl\.(File|Glob)\(\s*("[^"]+"|'[^']+')/g;
const PUNCT_RUN = /[{}[\]()=:,.]|[^ {}[\]()=:,.]+|\s+/g;

/** Extracts clickable `ref.<Kind>("id")` and `impl.File`/`impl.Glob` targets plus line metadata. */
export function analyzeAelLines(lines: readonly string[]): AelLineMeta[] {
  if (lines.length === 0) {
    return [];
  }
  // Reuse the TextMate grammar so docstrings and `#` comments (the only italic tokens in
  // `AEL_THEME`) are masked with same-length spaces without maintaining a second lexer.
  const tokenized = codeToTokensBase(aelShiki, lines.join('\n'), { lang: 'ael', theme: 'ael' });
  let seenBlock = false;
  /** Open brackets of the `forbids` value that spans the current line. */
  let forbidsDepth = 0;
  return lines.map((_, i) => {
    const tokens = tokenized[i] ?? [];
    const links = new Map<number, AelLink>();
    const code = tokens
      .map((token) =>
        ((token.fontStyle ?? 0) & ITALIC_FONT_STYLE) === 0
          ? token.content
          : ' '.repeat(token.content.length),
      )
      .join('');
    if (code.trim() === '') {
      return { blockStart: false, forbid: false, links };
    }

    const base = tokens[0]?.offset ?? 0;
    const isStringOffset = (offset: number): boolean =>
      tokens.some(
        (token) =>
          offset + base >= token.offset &&
          offset + base < token.offset + token.content.length &&
          token.color === AEL_COLOR_VARS.ink &&
          !token.fontStyle,
      );

    for (const match of code.matchAll(REF)) {
      if (isStringOffset(match.index ?? 0)) {
        continue;
      }
      // An `ael.Extern` is an entity of kind `component`.
      const kind = match[1] === 'Extern' ? 'component' : match[1]?.toLowerCase();
      const quoted = match[2];
      if (quoted === undefined) {
        continue;
      }
      const key = `${kind}.${quoted.slice(1, -1)}`;
      // `ref.Phase` names a phase of the enclosing state, which is not an entity and has no page.
      if (parseKey(key) === null) {
        continue;
      }
      links.set((match.index ?? 0) + match[0].length - quoted.length, { kind: 'entity', key });
    }

    for (const match of code.matchAll(IMPL_PATH)) {
      if (isStringOffset(match.index ?? 0)) {
        continue;
      }
      const targetKind = match[1];
      const quoted = match[2];
      if (quoted === undefined) {
        continue;
      }
      const path = quoted.slice(1, -1);
      // `impl.File` is always an exact file path even with `[id]` or `?`; `impl.Glob` links only
      // when it carries no glob metacharacters.
      if (targetKind === 'Glob' && isGlobPattern(path)) {
        continue;
      }
      links.set((match.index ?? 0) + match[0].length - quoted.length, { kind: 'file', path });
    }

    const isDecl = TOP_DECL.test(code);
    const blockStart = isDecl && seenBlock;
    if (isDecl) {
      seenBlock = true;
    }
    const opensForbids = forbidsDepth === 0 && FORBIDS_FIELD.test(code);
    const hasForbidRef =
      forbidsDepth > 0 &&
      [...code.matchAll(/\bref\.(?:Component|Extern)\(/g)].some(
        (match) => !isStringOffset(match.index ?? 0),
      );
    const forbid = opensForbids || hasForbidRef;
    if (opensForbids || forbidsDepth > 0) {
      let delta = 0;
      for (const token of tokens) {
        if (token.color !== AEL_COLOR_VARS.tertiary || token.fontStyle) {
          continue;
        }
        for (const ch of token.content) {
          if (ch === '[' || ch === '(' || ch === '{') {
            delta++;
          } else if (ch === ']' || ch === ')' || ch === '}') {
            delta--;
          }
        }
      }
      forbidsDepth = Math.max(0, forbidsDepth + delta);
    }
    return { blockStart, forbid, links };
  });
}

/**
 * Tokenizes AEL/KCL source into `@pierre/highlights`-compatible `ThemedToken[][]` with 0-based
 * per-line offsets, driven by `editors/textmate/ael.tmLanguage.json`.
 */
export function tokenizeAel(code: string): ThemedToken[][] {
  const lines = codeToTokensBase(aelShiki, code, { lang: 'ael', theme: 'ael' });
  return lines.map((line) => {
    const out: ThemedToken[] = [];
    let offset = 0;
    for (const raw of line) {
      const fontStyle = raw.fontStyle ? raw.fontStyle : undefined;
      // TextMate's binary tokenizer coalesces adjacent tokens with identical styles (e.g. `ref.`
      // or `)],`). Keep punctuation and namespace identifiers separate for structural wrapping.
      const parts =
        raw.color === AEL_COLOR_VARS.tertiary && fontStyle === undefined && raw.content.length > 1
          ? (raw.content.match(PUNCT_RUN) ?? [raw.content])
          : [raw.content];
      for (const content of parts) {
        out.push(
          fontStyle === undefined
            ? { content, offset, color: raw.color }
            : { content, offset, color: raw.color, fontStyle },
        );
        offset += content.length;
      }
    }
    return out;
  });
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
  let spaceCount = 0;
  while (spaceCount < text.length && text[spaceCount] === ' ') {
    spaceCount++;
  }
  return spaceCount;
}

/** Index of the `}` that closes the `{` at `open`, or `-1` if `open` is `-1` or nothing closes it. */
function matchingBrace(tokens: readonly ThemedToken[], open: number): number {
  let depth = 0;
  for (let i = Math.max(open, 0); i < tokens.length; i++) {
    const content = tokens[i]?.content;
    if (content === '{') {
      depth++;
    } else if (content === '}' && --depth === 0) {
      return i;
    }
  }
  return -1;
}

const NESTING = new Map([
  ['(', 1],
  ['[', 1],
  ['{', 1],
  [')', -1],
  [']', -1],
  ['}', -1],
]);

/** Indexes in `[from, to)` of the commas that no bracket opened in that range encloses. */
function topLevelCommas(tokens: readonly ThemedToken[], from: number, to: number): number[] {
  const commas: number[] = [];
  let depth = 0;
  for (let i = from; i < to; i++) {
    const content = tokens[i]?.content ?? '';
    depth += NESTING.get(content) ?? 0;
    if (content === ',' && depth === 0) {
      commas.push(i);
    }
  }
  return commas;
}

export function structuralBreaks(
  tokens: readonly ThemedToken[] | undefined,
  line: string,
): ReadonlyMap<number, number> | undefined {
  if (tokens === undefined || line.length < STRUCTURAL_WRAP_MIN) {
    return undefined;
  }
  const baseIndent = leadingSpaces(line);
  const nextNonSpace = (from: number): number => {
    let index = from;
    while (index < tokens.length && /^\s+$/.test(tokens[index]?.content ?? '')) {
      index++;
    }
    return index;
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
      for (const comma of topLevelCommas(tokens, firstInner, closeBrace)) {
        const after = nextNonSpace(comma + 1);
        const word = tokens[after]?.content;
        if (word !== undefined && CLAUSE_FIELDS.has(word)) {
          breaks.set(after, innerIndent);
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
    const isItem = (at: number) => ['ref', 'impl'].includes(tokens[at]?.content ?? '');
    const itemStarts: number[] = [];
    const first = nextNonSpace(openBracket + 1);
    if (first < closeBracket && isItem(first)) {
      itemStarts.push(first);
    }
    for (const comma of topLevelCommas(tokens, first, closeBracket)) {
      const after = nextNonSpace(comma + 1);
      if (after < closeBracket && isItem(after)) {
        itemStarts.push(after);
      }
    }
    if (itemStarts.length >= 2) {
      const innerIndent = Math.min(24, baseIndent + 4);
      for (const idx of itemStarts) {
        breaks.set(idx, innerIndent);
      }
      breaks.set(closeBracket, Math.min(20, baseIndent));
      return breaks;
    }
  }

  // Case 3: One reference with arguments (`ref.Component("ui", reason = "...")`).
  const openParen = tokens.findIndex((t) => t.content === '(');
  if (openParen !== -1 && tokens.some((t) => t.content === 'ref')) {
    let depth = 0;
    for (let i = openParen; i < tokens.length; i++) {
      const content = tokens[i]?.content;
      if (content === '(') {
        depth++;
      } else if (content === ')' && --depth === 0) {
        break;
      } else if (content === ',' && depth === 1) {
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
