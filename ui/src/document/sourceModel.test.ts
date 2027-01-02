import { describe, expect, it } from 'vitest';
import type { AnchoredSymbolDto, ResolvedAnchor } from '../ael/schema';
import type { SourceAnchor } from './sourceModel';
import {
  clampRange,
  clickRange,
  declarationRange,
  displayLines,
  lineHash,
  parseLineHash,
  sourceAnchors,
  sourceFindings,
  sourceRows,
  widestLine,
} from './sourceModel';

const resolved = (over: Partial<ResolvedAnchor> = {}): ResolvedAnchor => ({
  anchor: 'Pager',
  kind: 'code',
  dirty: false,
  start_line: 10,
  end_line: 20,
  entity: { kind: 'component', id: 'pager' },
  file: 'src/pager.c',
  pinned: 'signature',
  qualified: 'src::pager::Pager',
  ...over,
});

const anchor = (over: Partial<SourceAnchor>): SourceAnchor => ({
  entity: 'component.pager',
  kind: 'code',
  symbol: 's',
  start: 1,
  end: 1,
  dirty: false,
  ...over,
});

const contractAnchor = (over: Partial<AnchoredSymbolDto>): AnchoredSymbolDto => ({
  pin_state: 'match',
  entities: ['component.pager'],
  lines: [10, 20],
  signature: null,
  symbol: 'src::pager::Pager',
  ...over,
});

describe('a declaration', () => {
  const source = [
    'ael.Component("a") {',
    '    title = "A } in a \\" string" # and } in a comment',
    '    binds = [impl.Bind {code = [impl.Glob("a/**")]}]',
    '}',
    '',
    'ael.Extern("b")',
    'ael.Component("c") { title = "C" }',
  ];

  it.each<[string, number, number]>([
    ['ends at the brace that closes it', 1, 4],
    ['without a block is its line', 6, 6],
    ['may close on its first line', 7, 7],
  ])('%s', (_name, start, end) => {
    expect(declarationRange(start, source)).toEqual({ start, end });
  });

  it('ignores brackets, quotes, and comments inside multiline triple-quoted strings', () => {
    const withTripleQuotes = [
      'import ael',
      '',
      'ael.System {',
      '    title = "AEL"',
      '    description = """',
      'Unmatched } on its own line.',
      'Unmatched { and ( and # not a comment and a stray " quote.',
      'Escaped \\"\\"\\" stays inside even with } after it.',
      'Ends with escaped backslash \\\\""" # trailing } in a comment',
      "    notes = '''",
      "Single-quoted triple block with } and ' and # and escaped \\''' inside.",
      "'''",
      '    raw = r"""raw } and { and # across',
      'lines"""',
      '}',
      'ael.Term {',
      '    description = """',
      'Unmatched { and ( keep nothing open after closing.',
      '"""',
      '}',
      'ael.Component("after") {',
      '    title = "After"',
      '}',
    ];
    expect(declarationRange(3, withTripleQuotes)).toEqual({ start: 3, end: 15 });
    expect(declarationRange(16, withTripleQuotes)).toEqual({ start: 16, end: 20 });
    expect(declarationRange(21, withTripleQuotes)).toEqual({ start: 21, end: 23 });
  });

  it('handles single-quoted strings, escaped quotes, and comments with quotes', () => {
    const withSingleAndEscapes = [
      'ael.Component("quotes") {',
      '    title = \'single } and # and \\\' and " inside\' # comment with } and """',
      '    statement = "escaped \\" and } and \\\\" # comment with }',
      '    inline = """one-line } # " triple"""',
      "    raw = r'raw single } and #'",
      '}',
    ];
    expect(declarationRange(1, withSingleAndEscapes)).toEqual({ start: 1, end: 6 });
  });
});

describe('the `#L` range', () => {
  it.each<[string, string]>([
    ['one line, with or without its #', 'L42'],
    ['a range', '#L619-L706'],
    ['a range without the second L', 'L619-706'],
    ['a range given backwards', 'L20-L5'],
  ])('reads %s', (_name, hash) => {
    const range = parseLineHash(hash);
    expect(range).not.toBeNull();
    if (range !== null) {
      expect(parseLineHash(lineHash(range))).toEqual(range);
    }
  });

  it.each(['', 'spec', 'L0', 'L-3', 'L1-L0', 'Lx', 'L12-', 'line12'])('rejects %j', (hash) =>
    expect(parseLineHash(hash)).toBeNull(),
  );

  it('orders a range given backwards and writes one line without the dash', () => {
    expect(parseLineHash('L20-L5')).toEqual({ start: 5, end: 20 });
    expect(lineHash({ start: 7, end: 7 })).toBe('L7');
  });
});

describe('clickRange and clampRange', () => {
  it('a plain click selects the line alone; a shift-click extends from the range start, either way', () => {
    expect(clickRange(9, { start: 2, end: 4 }, false)).toEqual({ start: 9, end: 9 });
    expect(clickRange(9, { start: 4, end: 4 }, true)).toEqual({ start: 4, end: 9 });
    expect(clickRange(2, { start: 4, end: 6 }, true)).toEqual({ start: 2, end: 4 });
    expect(clickRange(2, null, true)).toEqual({ start: 2, end: 2 });
  });

  it('clamps a range to the file, and drops one wholly past its end', () => {
    expect(clampRange({ start: 90, end: 140 }, 100)).toEqual({ start: 90, end: 100 });
    expect(clampRange({ start: 101, end: 140 }, 100)).toBeNull();
  });
});

describe('sourceAnchors', () => {
  it('keeps only the file, keyed by entity and kind, with pin, purpose and dirtiness', () => {
    const out = sourceAnchors(
      'src/pager.c',
      [
        resolved({ purpose: 'One per open database file.', dirty: true }),
        resolved({ file: 'src/btree.c' }),
      ],
      [],
    );
    expect(out).toEqual([
      {
        entity: 'component.pager',
        kind: 'code',
        symbol: 'src::pager::Pager',
        start: 10,
        end: 20,
        purpose: 'One per open database file.',
        pinned: 'signature',
        dirty: true,
      },
    ]);
  });

  it('uses the engine anchor kind directly, even when unpinned or bound as both code and verifier', () => {
    const out = sourceAnchors(
      'ui/src/MapView.live.test.ts',
      [
        resolved({
          anchor: 'MapView.live.test::renders',
          kind: 'verifier',
          qualified: 'ui::src::MapView.live.test::renders',
          file: 'ui/src/MapView.live.test.ts',
          entity: { kind: 'invariant', id: 'crash_atomic_commit' },
          pinned: undefined,
        }),
        resolved({
          anchor: 'MapView.live.test::renders',
          kind: 'code',
          qualified: 'ui::src::MapView.live.test::renders',
          file: 'ui/src/MapView.live.test.ts',
          entity: { kind: 'invariant', id: 'crash_atomic_commit' },
          pinned: undefined,
        }),
      ],
      [],
    );
    expect(out.map((a) => [a.kind, a.symbol])).toEqual([
      ['code', 'ui::src::MapView.live.test::renders'],
      ['verifier', 'ui::src::MapView.live.test::renders'],
    ]);
  });

  it('keeps the purposes of shared code with the entity that declared them', () => {
    const shared = contractAnchor({
      entities: ['component.pager', 'interface.journal', 'operation.write'],
      purposes: {
        'component.pager': ['Owns the journal.'],
        'operation.write': ['Appends pages.', 'Syncs the journal.'],
      },
    });
    const indexed = resolved({
      entity: { kind: 'operation', id: 'write' },
      purpose: 'Appends pages.',
    });
    const out = sourceAnchors('src/pager.c', [indexed], [shared]);
    expect(out.map((a) => [a.entity, a.purpose])).toEqual([
      ['component.pager', 'Owns the journal.'],
      ['interface.journal', undefined],
      ['operation.write', 'Appends pages. Syncs the journal.'],
    ]);
  });

  it('adds what the contract anchors and the resolved anchors leave out, once per entity', () => {
    const contract = [
      contractAnchor({ signature: 'struct Pager' }),
      contractAnchor({
        entities: ['interface.journal', 'component.pager'],
        lines: [5, 7],
        purposes: { 'component.pager': ['Journal magic.'] },
        symbol: 'src::pager::aJournalMagic',
      }),
    ];
    const out = sourceAnchors('src/pager.c', [resolved()], contract);
    expect(out.map((a) => [a.start, a.entity, a.symbol])).toEqual([
      [5, 'component.pager', 'src::pager::aJournalMagic'],
      [5, 'interface.journal', 'src::pager::aJournalMagic'],
      [10, 'component.pager', 'src::pager::Pager'],
    ]);
    expect(out[0]?.purpose).toBe('Journal magic.');
  });
});

describe('sourceFindings', () => {
  it('keeps the findings located in the file, in line order', () => {
    const finding = (file: string | null, line: number, message: string) => ({
      loc: file === null ? null : { file, line },
      rule: 'arch/forbidden-dep' as const,
      severity: 'error' as const,
      message,
      entity: null,
    });
    const out = sourceFindings('src/a.rs', [
      finding('src/a.rs', 9, 'b'),
      finding('src/a.rs', 3, 'a'),
      finding('src/b.rs', 1, 'c'),
      finding(null, 1, 'd'),
    ]);
    expect(out.map((f) => [f.line, f.message, f.entity])).toEqual([
      [3, 'a', undefined],
      [9, 'b', undefined],
    ]);
  });
});

describe('sourceRows', () => {
  it('a band leads the line an anchor starts on; anchors sharing it share the band', () => {
    const firstAnchor = anchor({ start: 2, end: 4 });
    const secondAnchor = anchor({ entity: 'interface.x', start: 2, end: 2 });
    const thirdAnchor = anchor({ start: 4, end: 5 });
    const { rows, rowOf, cover } = sourceRows(5, [firstAnchor, secondAnchor, thirdAnchor], []);
    expect(rows.map((r) => `${r.type}:${r.line}`)).toEqual([
      'line:1',
      'band:2',
      'line:2',
      'line:3',
      'band:4',
      'line:4',
      'line:5',
    ]);
    expect(rows[1]).toEqual({
      type: 'band',
      line: 2,
      anchors: [firstAnchor, secondAnchor],
    });
    expect([...rowOf]).toEqual([0, 0, 2, 3, 5, 6]);
    expect([...cover]).toEqual([0, 0, 2, 1, 2, 1]);
  });

  it('a finding follows the line it flags; ones past the end pin to the last line', () => {
    const finding = (line: number) => ({
      line,
      rule: 'arch/forbidden-dep' as const,
      severity: 'error' as const,
      message: `${line}`,
    });
    const { rows, rowOf } = sourceRows(3, [], [finding(2), finding(2), finding(99)]);
    expect(rows.map((r) => `${r.type}:${r.line}`)).toEqual([
      'line:1',
      'line:2',
      'finding:2',
      'line:3',
      'finding:3',
    ]);
    expect(rows[2]?.type === 'finding' && rows[2].findings).toHaveLength(2);
    expect(rowOf[3]).toBe(3);
  });
});

describe('displayLines and widestLine', () => {
  it('opens no empty last line for a final newline, and counts a tab as four columns', () => {
    expect(displayLines(['a', 'b', ''])).toEqual(['a', 'b']);
    expect(displayLines([''])).toEqual(['']);
    expect(widestLine(['ab', '\tx', 'abcd'])).toBe(5);
  });
});
