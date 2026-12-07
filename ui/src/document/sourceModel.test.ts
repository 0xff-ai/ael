import { describe, expect, it } from 'vitest';
import type { AnchoredSymbolDto, ResolvedAnchor, ShowEntityDetail } from '../ael/schema';
import {
  clampRange,
  clickRange,
  displayLines,
  lineHash,
  parseLineHash,
  type SourceAnchor,
  sourceAnchors,
  sourceFindings,
  sourceRows,
  widestLine,
} from './sourceModel';

const resolved = (over: Partial<ResolvedAnchor>): ResolvedAnchor => ({
  anchor: 'src/pager.c#Pager',
  dirty: false,
  start_line: 10,
  end_line: 20,
  entity: { kind: 'component', id: 'pager' },
  file: 'src/pager.c',
  locked: 'signature',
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

const none = () => undefined;

describe('parseLineHash', () => {
  it('reads one line', () => {
    expect(parseLineHash('L42')).toEqual({ start: 42, end: 42 });
  });

  it('reads a range, with or without its #', () => {
    expect(parseLineHash('#L619-L706')).toEqual({ start: 619, end: 706 });
    expect(parseLineHash('L619-706')).toEqual({ start: 619, end: 706 });
  });

  it('orders a range given backwards', () => {
    expect(parseLineHash('L20-L5')).toEqual({ start: 5, end: 20 });
  });

  it.each(['', 'spec', 'L0', 'L-3', 'L1-L0', 'Lx', 'L12-', 'line12'])('rejects %j', (hash) => {
    expect(parseLineHash(hash)).toBeNull();
  });

  it('round-trips through lineHash', () => {
    for (const range of [
      { start: 7, end: 7 },
      { start: 3, end: 90 },
    ]) {
      expect(parseLineHash(lineHash(range))).toEqual(range);
    }
    expect(lineHash({ start: 7, end: 7 })).toBe('L7');
  });
});

describe('clickRange and clampRange', () => {
  it('a plain click selects the line alone', () => {
    expect(clickRange(9, { start: 2, end: 4 }, false)).toEqual({ start: 9, end: 9 });
  });

  it('a shift-click extends from the start of the current range, either way', () => {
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
  it('keeps only the file, keyed by entity, with lock, purpose and dirtiness', () => {
    const out = sourceAnchors(
      'src/pager.c',
      [
        resolved({ purpose: 'One per open database file.', dirty: true }),
        resolved({ file: 'src/btree.c' }),
      ],
      [],
      none,
    );
    expect(out).toEqual([
      {
        entity: 'component.pager',
        kind: 'code',
        symbol: 'src::pager::Pager',
        start: 10,
        end: 20,
        purpose: 'One per open database file.',
        locked: 'signature',
        dirty: true,
      },
    ]);
  });

  it('a label anchor is a label, whatever its lock', () => {
    const [label] = sourceAnchors(
      'src/pager.c',
      [
        resolved({
          anchor: '@ael-label hot_journal',
          qualified: '@ael-label hot_journal',
          start_line: 30,
          end_line: 30,
          locked: undefined,
        }),
      ],
      [],
      none,
    );
    expect(label?.kind).toBe('label');
    expect(label?.symbol).toBe('@ael-label hot_journal');
  });

  it('a verifier lock, or a binding under verified_by, makes a verifier', () => {
    const detail: Pick<ShowEntityDetail, 'impl_binding'> = {
      impl_binding: {
        verified_by: [{ kind: 'symbol', name: 'writeListSync', file: 'src/test6.c' }],
      },
    };
    const out = sourceAnchors(
      'src/test6.c',
      [
        resolved({
          anchor: 'src/test6.c#writeListSync',
          qualified: 'src::test6::writeListSync',
          file: 'src/test6.c',
          entity: { kind: 'invariant', id: 'crash_atomic_commit' },
          locked: undefined,
        }),
        resolved({
          anchor: 'src/test6.c#other',
          qualified: 'src::test6::other',
          file: 'src/test6.c',
          start_line: 40,
          end_line: 41,
          locked: 'verifier',
        }),
      ],
      [],
      (key) => (key === 'invariant.crash_atomic_commit' ? detail : undefined),
    );
    expect(out.map((a) => a.kind)).toEqual(['verifier', 'verifier']);
  });

  it('adds what the contract anchors and the resolved anchors leave out, once per entity', () => {
    const contract: AnchoredSymbolDto[] = [
      {
        lock_state: 'match',
        entities: ['component.pager'],
        lines: [10, 20],
        operation: null,
        signature: 'struct Pager',
        symbol: 'src::pager::Pager',
      },
      {
        lock_state: 'match',
        entities: ['interface.journal', 'component.pager'],
        lines: [5, 7],
        operation: null,
        purpose: 'Journal magic.',
        signature: null,
        symbol: 'src::pager::aJournalMagic',
      },
    ];
    const out = sourceAnchors('src/pager.c', [resolved({})], contract, none);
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
    const out = sourceFindings('src/a.rs', [
      {
        loc: { file: 'src/a.rs', line: 9 },
        rule: 'arch/forbidden-dep',
        severity: 'error',
        message: 'b',
        entity: { kind: 'component', id: 'a' },
      },
      {
        loc: { file: 'src/a.rs', line: 3 },
        rule: 'arch/visibility',
        severity: 'warning',
        message: 'a',
        entity: null,
      },
      {
        loc: { file: 'src/b.rs', line: 1 },
        rule: 'arch/visibility',
        severity: 'error',
        message: 'c',
        entity: null,
      },
      { loc: null, rule: 'arch/visibility', severity: 'error', message: 'd', entity: null },
    ]);
    expect(out.map((f) => [f.line, f.message, f.entity])).toEqual([
      [3, 'a', undefined],
      [9, 'b', 'component.a'],
    ]);
  });
});

describe('sourceRows', () => {
  it('a band leads the line an anchor starts on; anchors sharing it share the band', () => {
    const a = anchor({ start: 2, end: 4 });
    const b = anchor({ entity: 'interface.x', start: 2, end: 2 });
    const c = anchor({ start: 4, end: 5 });
    const { rows, rowOf, cover } = sourceRows(5, [a, b, c], []);
    expect(rows.map((r) => `${r.type}:${r.line}`)).toEqual([
      'line:1',
      'band:2',
      'line:2',
      'line:3',
      'band:4',
      'line:4',
      'line:5',
    ]);
    expect(rows[1]).toEqual({ type: 'band', line: 2, anchors: [a, b] });
    expect([...rowOf]).toEqual([0, 0, 2, 3, 5, 6]);
    expect([...cover]).toEqual([0, 0, 2, 1, 2, 1]);
  });

  it('a finding follows the line it flags; ones past the end pin to the last line', () => {
    const f = (line: number) => ({
      line,
      rule: 'arch/visibility' as const,
      severity: 'error' as const,
      message: `${line}`,
    });
    const { rows, rowOf } = sourceRows(3, [], [f(2), f(2), f(99)]);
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

  it('an empty file has no rows', () => {
    expect(sourceRows(0, [anchor({})], []).rows).toEqual([]);
  });
});

describe('displayLines and widestLine', () => {
  it('a final newline opens no empty last line', () => {
    expect(displayLines(['a', 'b', ''])).toEqual(['a', 'b']);
    expect(displayLines([''])).toEqual(['']);
  });

  it('counts a tab as four columns', () => {
    expect(widestLine(['ab', '\tx', 'abcd'])).toBe(5);
  });
});
