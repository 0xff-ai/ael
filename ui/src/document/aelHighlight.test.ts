import { describe, expect, it } from 'vitest';
import { analyzeAelLines, leadingSpaces, structuralBreaks, tokenizeAel } from './aelHighlight';

const SPEC = [
  '"""VDBE spec"""',
  'import ael',
  '',
  'ael.Component("vdbe") {',
  '    uses = [ref.Component("btree", purpose = "Cursors.")]',
  '    forbids = [ref.Component("wal", reason = "No direct WAL.")]',
  '    binds = [',
  '        impl.Bind {code = [impl.Glob("src/vdbe.c") {purpose = "Interpreter"}]}',
  '        security.Bind {privilege = "internal"}',
  '    ]',
  '}',
].join('\n');

describe('tokenizeAel', () => {
  it('preserves every character verbatim with exact offsets', () => {
    const tokenized = tokenizeAel(SPEC);
    expect(tokenized.map((line) => line.map((t) => t.content).join('')).join('\n')).toBe(SPEC);
    for (const line of tokenized) {
      let off = 0;
      for (const tok of line) {
        expect(tok.offset).toBe(off);
        off += tok.content.length;
      }
    }
  });

  it('gives the `Bind` of every pack the color of a binding', () => {
    const binds = tokenizeAel(SPEC)
      .flat()
      .filter((token) => token.content === 'Bind');
    expect(binds).toHaveLength(2);
    expect(new Set(binds.map((token) => token.color))).toEqual(new Set(['var(--ael-binding)']));
    const field = tokenizeAel('    binds = [')[0]?.find((token) => token.content === 'binds');
    expect(field?.color).toBe('var(--ael-field)');
  });
});

describe('keyword colours', () => {
  it('colors conditions, comprehensions and operators like the other keywords', () => {
    const keyword = tokenizeAel('import ael')[0]?.[0];
    const words = ['if', 'else', 'for', 'in', 'not', 'and', 'or'];
    const tokens = tokenizeAel(
      '[x for x in xs if x not in ys and a or b] if order else notes',
    ).flat();
    for (const word of words) {
      expect(tokens.find((token) => token.content === word)).toMatchObject({
        color: keyword?.color,
        fontStyle: keyword?.fontStyle,
      });
    }
    // A name that only starts with a keyword is not one.
    for (const name of ['order', 'notes']) {
      expect(tokens.find((token) => token.content === name)?.fontStyle).toBeUndefined();
    }
  });
});

describe('field colours', () => {
  it('colors a field the same whether it is assigned or appended to', () => {
    const color = (line: string) => tokenizeAel(line)[0]?.[0]?.color;
    for (const field of ['forbids', 'uses']) {
      expect(color(`${field} += []`)).toBe(color(`${field} = []`));
    }
    expect(color('forbids += []')).not.toBe(color('uses += []'));
    expect(color('uses == []')).not.toBe(color('uses = []'));
  });
});

describe('reference colours', () => {
  it('gives a reference the colour of its declaration', () => {
    const color = (line: string, content: string) =>
      tokenizeAel(line)[0]?.find((token) => token.content === content)?.color;
    for (const kind of [
      'Component',
      'Extern',
      'Interface',
      'State',
      'Operation',
      'Invariant',
      'Flow',
      'Phase',
      'Decision',
    ]) {
      const declared = color(`ael.${kind}("x")`, kind);
      expect(declared).toBeDefined();
      expect(color(`ref.${kind}("x")`, kind)).toBe(declared);
      expect(color(`ref.${kind}("x")`, '"x"')).toBe(declared);
    }
  });
});

describe('analyzeAelLines', () => {
  it('detects block headers, forbid lines, and clickable links to referenced entities', () => {
    const lines = [
      'ael.Component("vdbe") {',
      '    calls = [ref.Operation("get_page")]',
      '    forbids = [ref.Component("wal")]',
      '    binds = [',
      '        impl.Bind {code = [impl.Glob("src/vdbe.c"), impl.Glob("src/vdbe*.c")]}',
      '    ]',
      '}',
      'ael.Component("wal") {title = "WAL"}',
    ];
    const meta = analyzeAelLines(lines);
    // Only an entity starts a block: a `Bind` belongs to the one around it.
    expect(meta.map((line) => line.blockStart)).toEqual([
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      true,
    ]);
    expect(meta[2]?.forbid).toBe(true);
    expect([...(meta[1]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'operation.get_page' },
    ]);
    expect([...(meta[2]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.wal' },
    ]);
    // Concrete file links are clickable; wildcard globs are not.
    expect([...(meta[4]?.links.values() ?? [])]).toEqual([{ kind: 'file', path: 'src/vdbe.c' }]);
  });

  it('links the operation of a transition but not its phases', () => {
    const [meta] = analyzeAelLines([
      'ael.Transition {from = ref.Phase("open"), to = ref.Phase("sealed"), via = [ref.Operation("seal")]}',
    ]);
    expect([...(meta?.links.values() ?? [])]).toEqual([{ kind: 'entity', key: 'operation.seal' }]);
  });

  it('links the owner of a state and the state itself', () => {
    const line = '    owner = ref.Component("log"), derived_from = ref.State("journal")';
    const [meta] = analyzeAelLines([line]);
    expect(meta?.links).toEqual(
      new Map([
        [line.indexOf('"log"'), { kind: 'entity', key: 'component.log' }],
        [line.indexOf('"journal"'), { kind: 'entity', key: 'state.journal' }],
      ]),
    );
    // The ID has the colour of the constructor before it.
    const tokens = tokenizeAel(line)[0] ?? [];
    const colorOf = (content: string) => tokens.find((t) => t.content === content)?.color;
    expect(colorOf('"journal"')).toBe(colorOf('State'));
    expect(colorOf('State')).not.toBe(colorOf('ref'));
  });

  it('keeps links and forbid marks on references with arguments', () => {
    const meta = analyzeAelLines([
      '    uses = [ref.Component("btree")]',
      '    forbids = [',
      '        ref.Component("api", per = ref.Decision("log_first"))',
      '        ref.Component(',
      '            "ui", reason = "No (HTTP] layer."',
      '        )',
      '    ]',
      '    implements = [ref.Interface("sql")]',
    ]);
    expect(meta.map((line) => line.forbid)).toEqual([
      false,
      true,
      true,
      true,
      false,
      false,
      false,
      false,
    ]);
    expect([...(meta[2]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.api' },
      { kind: 'entity', key: 'decision.log_first' },
    ]);
  });

  it('links an extern to its component page, and a constructor that ael.ref lacks to nothing', () => {
    const meta = analyzeAelLines([
      '    forbids = [',
      '        ref.Extern("etcd", reason = "Only the API server talks to etcd.")',
      '    ]',
      `    uses = [ref.${'component'}("btree")]`,
    ]);
    expect(meta[1]?.forbid).toBe(true);
    expect([...(meta[1]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.etcd' },
    ]);
    expect(meta[3]?.links.size).toBe(0);
  });

  it('detects anonymous Context blocks (ael.System and ael.Term)', () => {
    const meta = analyzeAelLines([
      'import ael',
      'ael.System {',
      '    title = "Gorilla Mux"',
      '}',
      'ael.Term {',
      '    title = "Route"',
      '}',
    ]);
    expect(meta[1]?.blockStart).toBe(false);
    expect(meta[4]?.blockStart).toBe(true);
  });
});

describe('leadingSpaces', () => {
  it('counts leading ASCII spaces and stops at non-space characters', () => {
    expect(leadingSpaces('')).toBe(0);
    expect(leadingSpaces('ael.Component("vdbe")')).toBe(0);
    expect(leadingSpaces('    uses = []')).toBe(4);
    expect(leadingSpaces('        ')).toBe(8);
    expect(leadingSpaces('  \tuses = []')).toBe(2);
    expect(leadingSpaces('\t  uses = []')).toBe(0);
  });
});

describe('structuralBreaks', () => {
  it('breaks long inline Transition structs at semantic field clauses', () => {
    const line =
      '        ael.Transition { from = ref.Phase("VALID"), to = ref.Phase("REQUIRESEEK"), via = [ref.Operation("save_cursors")], condition = "another cursor modifies the tree" }';
    const [tokens] = tokenizeAel(line);
    const breaks = structuralBreaks(tokens ?? [], line);
    expect([...(breaks?.keys() ?? [])].map((idx) => tokens?.[idx]?.content)).toEqual([
      'from',
      'via',
      'condition',
      '}',
    ]);
  });

  it('starts each anchor of an inline list on its own line', () => {
    const line =
      '    code = [impl.File("src/wal.rs") {purpose = "Appends records."}, impl.Symbol("replay") {purpose = "Reads them back."}]';
    const [tokens] = tokenizeAel(line);
    const breaks = structuralBreaks(tokens ?? [], line);
    expect([...(breaks?.keys() ?? [])].map((idx) => tokens?.[idx]?.content)).toEqual([
      'impl',
      'impl',
      ']',
    ]);
  });
});
