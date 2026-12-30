// The Markdown `ael inspect` and `ael diff` print, read back into blocks so the Workbench can
// typeset exactly what an agent receives: same sections, same order, same words. Total and
// lossless: every line lands in exactly one block, a block keeps its raw lines, and anything
// the reader does not recognise is a
// `text` block shown verbatim. Inline spans are split the same way.

export type MarkdownBlock =
  | { kind: 'blank'; raw: string }
  /** `# …` to `#### …`. */
  | { kind: 'heading'; level: 1 | 2 | 3 | 4; text: string; raw: string }
  /** `**Label:** text` on its own line. */
  | { kind: 'field'; label: string; text: string; raw: string }
  /** `- text`, nested two spaces per level. */
  | { kind: 'item'; depth: number; text: string; raw: string }
  /** A fenced block; `closed` false when the closing fence is missing. */
  | { kind: 'code'; lang: string; body: string; closed: boolean; raw: string }
  /** A line that is one `_…_` emphasis: the notes and footers. */
  | { kind: 'note'; text: string; raw: string }
  /** `> …`. */
  | { kind: 'quote'; text: string; raw: string }
  | { kind: 'text'; text: string; raw: string };

interface MarkdownSection {
  /** The `##` heading; null for what precedes the first one (title, match line). */
  title: string | null;
  blocks: MarkdownBlock[];
}

const HEADING = /^(#{1,4}) (.*)$/;
const FIELD = /^\*\*([^*]+):\*\* (.*)$/;
const ITEM = /^((?: {2})*)- (.*)$/;
const NOTE = /^_(.+)_$/;
const FENCE = /^```(.*)$/;

export function parseMarkdown(markdown: string): MarkdownBlock[] {
  const lines = markdown.split('\n');
  const out: MarkdownBlock[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? '';
    const fence = FENCE.exec(line);
    if (fence !== null) {
      let j = i + 1;
      while (j < lines.length && lines[j] !== '```') {
        j++;
      }
      const closed = j < lines.length;
      const last = closed ? j : lines.length - 1;
      out.push({
        kind: 'code',
        lang: fence[1] ?? '',
        body: lines.slice(i + 1, closed ? j : lines.length).join('\n'),
        closed,
        raw: lines.slice(i, last + 1).join('\n'),
      });
      i = last;
      continue;
    }
    out.push(parseLine(line));
  }
  return out;
}

function parseLine(raw: string): MarkdownBlock {
  if (raw.trim() === '') {
    return { kind: 'blank', raw };
  }
  const heading = HEADING.exec(raw);
  if (heading !== null) {
    const level = (heading[1] ?? '#').length as 1 | 2 | 3 | 4;
    return { kind: 'heading', level, text: heading[2] ?? '', raw };
  }
  const field = FIELD.exec(raw);
  if (field !== null) {
    return { kind: 'field', label: field[1] ?? '', text: field[2] ?? '', raw };
  }
  const item = ITEM.exec(raw);
  if (item !== null) {
    return { kind: 'item', depth: (item[1] ?? '').length / 2, text: item[2] ?? '', raw };
  }
  const note = NOTE.exec(raw);
  if (note !== null && !(note[1] ?? '').includes('_ ')) {
    return { kind: 'note', text: note[1] ?? '', raw };
  }
  if (raw.startsWith('> ')) {
    return { kind: 'quote', text: raw.slice(2), raw };
  }
  return { kind: 'text', text: raw, raw };
}

/** The blocks' raw text, which is the Markdown they were parsed from. */
export const unparse = (blocks: readonly MarkdownBlock[]): string =>
  blocks.map((b) => b.raw).join('\n');

/** Blocks split at `##` headings, the heading itself left out. */
export function markdownSections(blocks: readonly MarkdownBlock[]): MarkdownSection[] {
  const sections: MarkdownSection[] = [{ title: null, blocks: [] }];
  for (const block of blocks) {
    if (block.kind === 'heading' && block.level === 2) {
      sections.push({ title: block.text, blocks: [] });
    } else {
      sections.at(-1)?.blocks.push(block);
    }
  }
  return sections.filter((s) => s.title !== null || s.blocks.some((b) => b.kind !== 'blank'));
}

export type Span =
  | { kind: 'text'; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'strong'; text: string }
  | { kind: 'em'; text: string }
  /** `[PINNED: verifier]`, `[DIRTY]`, `[THIS FILE]`, `[TRUNCATED]`, `[UNRESOLVED — …]`… `coded`: set in backticks. */
  | { kind: 'badge'; text: string; coded?: boolean };

const BADGE = /^\[(?:PINNED|DIRTY|THIS FILE|TRUNCATED|UNRESOLVED|BREAKING|WAIVED|UNUSED)[^\]]*\]/;

/** Inline spans of one line: code spans, badges, strong and emphasis; the rest text. */
export function parseSpans(text: string): Span[] {
  const out: Span[] = [];
  let plain = '';
  const flush = () => {
    if (plain !== '') {
      out.push({ kind: 'text', text: plain });
    }
    plain = '';
  };
  let i = 0;
  while (i < text.length) {
    const rest = text.slice(i);
    const ch = text[i];
    if (ch === '`') {
      const end = text.indexOf('`', i + 1);
      if (end > i) {
        flush();
        const inner = text.slice(i + 1, end);
        // `` `[THIS FILE]` `` is a badge set in code.
        out.push(
          BADGE.test(inner)
            ? { kind: 'badge', text: inner, coded: true }
            : { kind: 'code', text: inner },
        );
        i = end + 1;
        continue;
      }
    }
    if (ch === '[') {
      const badge = BADGE.exec(rest);
      if (badge !== null) {
        flush();
        out.push({ kind: 'badge', text: badge[0] });
        i += badge[0].length;
        continue;
      }
    }
    if (rest.startsWith('**')) {
      const end = text.indexOf('**', i + 2);
      if (end > i + 2) {
        flush();
        out.push({ kind: 'strong', text: text.slice(i + 2, end) });
        i = end + 2;
        continue;
      }
    }
    if (ch === '_' && (i === 0 || text[i - 1] === ' ')) {
      const end = text.indexOf('_', i + 1);
      if (end > i + 1 && (end === text.length - 1 || /[\s.,;:)]/.test(text[end + 1] ?? ''))) {
        flush();
        out.push({ kind: 'em', text: text.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }
    plain += ch;
    i++;
  }
  flush();
  return out;
}

/** The raw text of spans: the line they came from. */
export const unparseSpans = (spans: readonly Span[]): string => spans.map(unparseSpan).join('');

function unparseSpan(span: Span): string {
  switch (span.kind) {
    case 'text':
      return span.text;
    case 'code':
      return `\`${span.text}\``;
    case 'strong':
      return `**${span.text}**`;
    case 'em':
      return `_${span.text}_`;
    case 'badge':
      return span.coded === true ? `\`${span.text}\`` : span.text;
  }
}

/** `path:12-40` or `path:12`: a code location as the CLI prints it. */
export function locationOf(text: string): { file: string; start: number; end: number } | null {
  const match = /^([^\s:`]+):(\d+)(?:-(\d+))?$/.exec(text);
  if (match === null) {
    return null;
  }
  const start = Number(match[2]);
  return { file: match[1] ?? '', start, end: match[3] === undefined ? start : Number(match[3]) };
}
