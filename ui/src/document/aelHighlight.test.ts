import { describe, expect, it } from 'vitest';
import { analyzeAelLines, structuralBreaks, tokenizeAel } from './aelHighlight';

describe('tokenizeAel', () => {
  it('preserves every character verbatim with exact offsets', () => {
    const sample = [
      '"""VDBE spec"""',
      'import ael',
      '',
      'ael.Component("vdbe") {',
      '    uses = [ael.Use(ref.component("btree")) { purpose = "Cursors." }]',
      '    forbids = [ael.Forbid(ref.component("wal")) { reason = "No direct WAL." }]',
      '}',
      'impl.Bind(ref.component("vdbe")) {',
      '    owns = [impl.glob("src/vdbe.c", purpose = "Interpreter")]',
      '}',
    ].join('\n');
    const tokenized = tokenizeAel(sample);
    const reconstructed = tokenized.map((line) => line.map((t) => t.content).join('')).join('\n');
    expect(reconstructed).toBe(sample);
    for (const line of tokenized) {
      let off = 0;
      for (const tok of line) {
        expect(tok.offset).toBe(off);
        off += tok.content.length;
      }
    }
  });

  it('colors entity kinds, ref class names, and ref targets by layer, highlights fields, impl bindings, and marks Forbid in coral', () => {
    const [comp, field, inv, chain, forbid, bind, sym] = tokenizeAel(
      [
        'ael.Component("vdbe") {',
        '    title = "VDBE"',
        'ael.Invariant("acid") {',
        '    uses = [ael.Use(ref.component("pager").operation("get_page"))]',
        '    ael.Forbid(ref.component("wal"))',
        'impl.Bind(ref.component("vdbe")) {',
        '    code = [impl.symbol("sqlite3VdbeExec", file = "src/vdbe.c")]',
      ].join('\n'),
    );
    expect(comp?.find((t) => t.content === 'Component')?.color).toBe(
      'var(--ael-layer-architecture)',
    );
    const titleTok = field?.find((t) => t.content === 'title');
    expect(titleTok?.color).toBe('var(--ael-field)');
    expect(titleTok?.fontStyle).toBeUndefined();
    expect(inv?.find((t) => t.content === 'Invariant')?.color).toBe('var(--ael-layer-intent)');
    expect(chain?.find((t) => t.content === 'Use')?.color).toBe('var(--ael-layer-architecture)');
    expect(chain?.find((t) => t.content === 'component')?.color).toBe(
      'var(--ael-layer-architecture)',
    );
    expect(chain?.find((t) => t.content === '"pager"')?.color).toBe(
      'var(--ael-layer-architecture)',
    );
    expect(chain?.find((t) => t.content === 'operation')?.color).toBe('var(--ael-layer-behavior)');
    expect(chain?.find((t) => t.content === '"get_page"')?.color).toBe('var(--ael-layer-behavior)');
    expect(forbid?.find((t) => t.content === 'Forbid')?.color).toBe('var(--ael-forbid)');
    expect(forbid?.find((t) => t.content === 'ref')?.color).toBe('var(--ael-tertiary)');
    expect(forbid?.find((t) => t.content === 'component')?.color).toBe(
      'var(--ael-layer-architecture)',
    );
    const walTok = forbid?.find((t) => t.content === '"wal"');
    expect(walTok?.color).toBe('var(--ael-layer-architecture)');
    expect(walTok?.fontStyle).toBe(2);
    expect(bind?.find((t) => t.content === 'impl')?.color).toBe('var(--ael-binding)');
    const bindTok = bind?.find((t) => t.content === 'Bind');
    expect(bindTok?.color).toBe('var(--ael-binding)');
    expect(bindTok?.fontStyle).toBe(2);
    expect(sym?.find((t) => t.content === 'impl')?.color).toBe('var(--ael-binding)');
    expect(sym?.find((t) => t.content === 'symbol')?.color).toBe('var(--ael-binding)');
  });
});

describe('analyzeAelLines', () => {
  it('detects block headers, forbid lines, and clickable links for every segment of a ref chain', () => {
    const lines = [
      'ael.Component("vdbe") {',
      '    uses = [ael.Use(ref.component("pager").operation("get_page"))]',
      '    forbids = [ael.Forbid(ref.component("wal"))]',
      '}',
      'impl.Bind(ref.component("vdbe")) {',
      '    owns = [impl.glob("src/vdbe.c"), impl.glob("src/vdbe*.c")]',
      '}',
    ];
    const meta = analyzeAelLines(lines);
    expect(meta[0]?.blockStart).toBe(false);
    expect(meta[4]?.blockStart).toBe(true);
    expect(meta[2]?.forbid).toBe(true);
    expect([...(meta[1]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.pager' },
      { kind: 'entity', key: 'operation.pager::get_page' },
    ]);
    expect([...(meta[2]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.wal' },
    ]);
    // Concrete file links are clickable; wildcard globs are not.
    expect([...(meta[5]?.links.values() ?? [])]).toEqual([{ kind: 'file', path: 'src/vdbe.c' }]);
  });
});

describe('structuralBreaks', () => {
  it('breaks long inline Transition structs at semantic field clauses', () => {
    const line =
      '        ael.Transition { from = "VALID", to = "REQUIRESEEK", via = [ref.component("btree").operation("save_cursors")], condition = "another cursor modifies the tree" }';
    const [tokens] = tokenizeAel(line);
    const breaks = structuralBreaks(tokens, line);
    expect(breaks).toBeDefined();
    const brokenWords = [...(breaks?.keys() ?? [])].map((idx) => tokens?.[idx]?.content);
    expect(brokenWords).toEqual(['from', 'via', 'condition', '}']);
  });
});
