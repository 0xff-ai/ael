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

  it('gives the `Bind` of every pack one color, apart from the `binds` field', () => {
    const binds = tokenizeAel(SPEC)
      .flat()
      .filter((token) => token.content === 'Bind');
    expect(binds).toHaveLength(2);
    const [color, ...others] = new Set(binds.map((token) => token.color));
    expect(color).toBeDefined();
    expect(others).toEqual([]);
    const field = tokenizeAel('    binds = [')[0]?.find((token) => token.content === 'binds');
    expect(field?.color).toBeDefined();
    expect(field?.color).not.toBe(color);
  });
});

describe('keyword and field colours', () => {
  it('highlights KCL keywords, Undefined, and all assignment operators without touching == or prefixes', () => {
    const kw = tokenizeAel('import ael')[0]?.[0];
    const tokens = tokenizeAel('if for lambda assert Undefined order notes').flat();
    for (const word of ['if', 'for', 'lambda', 'assert']) {
      expect(tokens.find((t) => t.content === word)).toMatchObject({
        color: kw?.color,
        fontStyle: kw?.fontStyle,
      });
    }
    expect(tokens.find((t) => t.content === 'Undefined')?.color).toBe(
      'var(--ael-layer-architecture)',
    );
    expect(tokens.find((t) => t.content === 'order')?.fontStyle).toBeUndefined();

    const color = (line: string) => tokenizeAel(line)[0]?.[0]?.color;
    for (const op of ['=', '+=', ':=', '|=']) {
      expect(color(`forbids ${op} []`)).toBe('var(--ael-forbid)');
      expect(color(`uses ${op} []`)).toBe('var(--ael-field)');
    }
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

  it('distinguishes impl.File with brackets from impl.Glob patterns', () => {
    const [meta] = analyzeAelLines([
      '    code = [impl.File("app/[id]/page.tsx"), impl.Glob("app/[ab]/page.tsx"), impl.Glob("app/layout.tsx"), impl.File(\'weird?.txt\')]',
    ]);
    expect([...(meta?.links.values() ?? [])]).toEqual([
      { kind: 'file', path: 'app/[id]/page.tsx' },
      { kind: 'file', path: 'app/layout.tsx' },
      { kind: 'file', path: 'weird?.txt' },
    ]);
  });

  it('links multi-arg and single-quoted refs including whitespace after paren', () => {
    const line = `    uses = [ref.Component( "api", reason = "ok"), ref.State( 'wal' )]`;
    const [meta] = analyzeAelLines([line]);
    expect([...(meta?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.api' },
      { kind: 'entity', key: 'state.wal' },
    ]);
    const tokens = tokenizeAel(line)[0] ?? [];
    expect(tokens.find((t) => t.content === "'wal'")?.color).toBe('var(--ael-layer-architecture)');
  });

  it('ignores refs and forbids inside mid-line multiline docstrings and resumes after closing', () => {
    const lines = [
      'ael.Component("api") {',
      '    description = """',
      '    forbids = [ref.Component("fake")]',
      '    """',
      '    uses = [ref.Component("real")]',
      "    notes = '''",
      '    ref.Component("also_fake")',
      "    ''' # trailing",
      '    forbids = [ref.Component("wal")]',
      '}',
    ];
    const meta = analyzeAelLines(lines);
    expect(meta[2]?.forbid).toBe(false);
    expect(meta[2]?.links.size).toBe(0);
    expect([...(meta[4]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.real' },
    ]);
    expect(meta[6]?.links.size).toBe(0);
    expect(meta[8]?.forbid).toBe(true);
    expect([...(meta[8]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.wal' },
    ]);
    // Tokenizer preserves verbatim text with multiline ''' and """ too.
    const text = lines.join('\n');
    const tokens = tokenizeAel(text);
    expect(tokens.map((l) => l.map((t) => t.content).join('')).join('\n')).toBe(text);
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

  it('ignores ref and impl calls embedded inside string literals', () => {
    const meta = analyzeAelLines([
      'ael.Component("api") {',
      "    statement = \"See ref.Component('wal') and impl.File('src/wal.rs').\"",
      '    forbids = [',
      '        ref.Component(',
      '            "ui", reason = "Do not call ref.Component(\'wal\') here."',
      '        )',
      '    ]',
      '    uses = [ref.Component("wal")]',
      '}',
    ]);
    expect(meta[1]?.links.size).toBe(0);
    expect(meta[4]?.forbid).toBe(false);
    expect(meta[4]?.links.size).toBe(0);
    expect([...(meta[7]?.links.values() ?? [])]).toEqual([
      { kind: 'entity', key: 'component.wal' },
    ]);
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
