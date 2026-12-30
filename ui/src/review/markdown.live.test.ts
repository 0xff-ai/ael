import { describe, expect, it } from 'vitest';
import { RenderedContext, RenderedDiff } from '../ael/schema';
import { fixture } from '../testing/live';
import {
  locationOf,
  markdownSections,
  parseMarkdown,
  parseSpans,
  unparse,
  unparseSpans,
} from './markdown';

const context = fixture('self/rendered/inspect.json', RenderedContext);
const full = fixture('self/rendered/inspect-full.json', RenderedContext);
const diff = fixture('self/rendered/diff.json', RenderedDiff);

describe('parseMarkdown', () => {
  it('is lossless on the context, essential and full, and the diff', () => {
    for (const markdown of [context.markdown, full.markdown, diff.markdown]) {
      expect(unparse(parseMarkdown(markdown))).toBe(markdown);
    }
    // Splitting into sections keeps every block, under the level-2 headings in document order.
    const blocks = parseMarkdown(full.markdown);
    const headings = blocks.filter((b) => b.kind === 'heading' && b.level === 2);
    const sections = markdownSections(blocks);
    expect(headings.length).toBeGreaterThan(0);
    expect(sections.flatMap((s) => (s.title === null ? [] : [s.title]))).toEqual(
      headings.map((h) => (h.kind === 'heading' ? h.text : '')),
    );
    expect(sections.flatMap((s) => s.blocks)).toEqual(blocks.filter((b) => !headings.includes(b)));
    // The title comes first, before any section.
    const [head] = sections;
    expect(head?.title).toBeNull();
    expect(head?.blocks.some((b) => b.kind === 'heading' && b.level === 1)).toBe(true);
  });

  it('keeps an unterminated fence as an unclosed code block', () => {
    const blocks = parseMarkdown('## Snippets\n```rust\nfn a() {\n// cut');
    expect(blocks.at(-1)).toMatchObject({ kind: 'code', lang: 'rust', closed: false });
    expect(unparse(blocks)).toBe('## Snippets\n```rust\nfn a() {\n// cut');
  });
});

describe('parseSpans', () => {
  it('splits code, badges, strong and emphasis, losslessly', () => {
    const line =
      '`[THIS FILE]` `session::Engine` (`state.b`) → `src/a.rs:44-49` [PINNED: signature] **x** _y_';
    const spans = parseSpans(line);
    expect(spans.filter((s) => s.kind !== 'text').map((s) => s.kind)).toEqual([
      'badge',
      'code',
      'code',
      'code',
      'badge',
      'strong',
      'em',
    ]);
    expect(unparseSpans(spans)).toBe(line);
  });

  it('round-trips every line of the live Markdown', () => {
    for (const markdown of [full.markdown, diff.markdown]) {
      for (const line of markdown.split('\n')) {
        expect(unparseSpans(parseSpans(line))).toBe(line);
      }
    }
  });
});

describe('locationOf', () => {
  it('reads path:start-end and path:line', () => {
    expect(locationOf('src/a.rs:4-9')).toEqual({ file: 'src/a.rs', start: 4, end: 9 });
    expect(locationOf('src/a.rs:4')).toEqual({ file: 'src/a.rs', start: 4, end: 4 });
    expect(locationOf('component.a')).toBeNull();
  });
});
