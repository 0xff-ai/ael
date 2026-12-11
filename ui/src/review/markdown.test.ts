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
const unlimited = fixture('self/rendered/inspect-unlimited.json', RenderedContext);
const diff = fixture('self/rendered/diff.json', RenderedDiff);

describe('parseMarkdown', () => {
  it('is lossless on the context, clamped and unlimited, and the diff', () => {
    for (const markdown of [context.markdown, unlimited.markdown, diff.markdown]) {
      expect(unparse(parseMarkdown(markdown))).toBe(markdown);
    }
    // The context sections read in the order `ael inspect` prints them, the title first.
    const titles = markdownSections(parseMarkdown(unlimited.markdown)).map((s) => s.title);
    const order = ['Must not violate', 'Verify after editing', 'Anchors & behavior', 'Rationale'];
    const present = titles.filter((t): t is string => t !== null && order.includes(t));
    expect(present).toEqual(order.filter((t) => titles.includes(t)));
    expect(present.length).toBeGreaterThanOrEqual(3);
    // The title comes first, before any section.
    const [head] = markdownSections(parseMarkdown(unlimited.markdown));
    expect(head?.title).toBeNull();
    expect(head?.blocks.some((b) => b.kind === 'heading' && b.level === 1)).toBe(true);
  });

  it('keeps a fence the budget cut as an unclosed code block', () => {
    const blocks = parseMarkdown('## Snippets\n```rust\nfn a() {\n// cut');
    expect(blocks.at(-1)).toMatchObject({ kind: 'code', lang: 'rust', closed: false });
    expect(unparse(blocks)).toBe('## Snippets\n```rust\nfn a() {\n// cut');
  });
});

describe('parseSpans', () => {
  it('splits code, badges, strong and emphasis, losslessly', () => {
    const line =
      '`[THIS FILE]` `session::Engine` (`state.a::b`) → `src/a.rs:44-49` [LOCKED: signature] **x** _y_';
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
    for (const markdown of [unlimited.markdown, diff.markdown]) {
      for (const line of markdown.split('\n')) expect(unparseSpans(parseSpans(line))).toBe(line);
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
