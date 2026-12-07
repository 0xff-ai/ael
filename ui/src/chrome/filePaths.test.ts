import { describe, expect, it } from 'vitest';
import type { ShowEntityDetail } from '../ael/schema';
import { ancestorsOf, filePath, fileStatuses, findingsByFile, workspaceFiles } from './filePaths';

const detail = (over: Partial<ShowEntityDetail> & { id?: string }): ShowEntityDetail => ({
  entity: {
    key: { kind: 'component', id: over.id ?? 'pager' },
    title: 'Pager',
    statement: 's',
    loc: { file: '.ael/pager/pager.k', line: 3 },
  } as ShowEntityDetail['entity'],
  ...over,
});

describe('filePath', () => {
  it.each([
    ['src/pager.c', 'src/pager.c'],
    ['./src/pager.c', 'src/pager.c'],
    ['src/**/*.c', null],
    ['src/', null],
    ['/etc/passwd', null],
    ['src/../x.c', null],
    ['crates::ael-ast::src::git::tests::links', null],
    ['', null],
  ])('%j is %j', (raw, path) => {
    expect(filePath(raw)).toBe(path);
  });
});

describe('workspaceFiles', () => {
  it('gathers declarations, bound code, verifiers and owned files once, sorted, without globs', () => {
    const files = workspaceFiles(
      [
        detail({
          impl_binding: {
            code: [
              { kind: 'symbol', name: 'Pager', file: 'src/pager.c' },
              { kind: 'label', tag: 'x' },
            ],
            verified_by: [{ kind: 'file', path: 'test/pager1.test' }],
            owns: ['src/pager.c', 'src/pager*.h'],
            own_purposes: { 'src/bitvec.c': 'Tracks journaled pages.' },
          },
        }),
      ],
      undefined,
      ['./README.md'],
    );
    expect(files).toEqual([
      '.ael/pager/pager.k',
      'README.md',
      'src/bitvec.c',
      'src/pager.c',
      'test/pager1.test',
    ]);
  });

  it('adds what the scan read', () => {
    const files = workspaceFiles([], {
      clusters: [
        {
          directory: 'src',
          external_dir_imports: [],
          file_count: 1,
          files: ['src/main.c'],
          owns_globs: [],
          public_functions_count: 0,
        } as never,
      ],
      modules: [
        {
          crate_imports: [],
          file: 'src/util.c',
          lines: 10,
          module: 'util',
          owns_glob: 'src/util.c',
          public_functions: [],
          public_types: [],
        },
      ],
      tests: ['test/util.test'],
      unresolved_symbol_count: 0,
    });
    expect(files).toEqual(['src/main.c', 'src/util.c', 'test/util.test']);
  });
});

describe('fileStatuses', () => {
  it('marks a file with an anchor modified against HEAD, and only known files', () => {
    expect(
      fileStatuses(
        ['src/a.c', 'src/b.c'],
        [
          { file: 'src/a.c', dirty: true },
          { file: 'src/b.c', dirty: false },
          { file: 'src/z.c', dirty: true },
        ],
        [],
      ),
    ).toEqual([{ path: 'src/a.c', status: 'modified' }]);
  });

  it('with the diff on, a spec file declaring an added entity is added, a changed one modified', () => {
    const statuses = fileStatuses(
      ['.ael/a.k', '.ael/b.k'],
      [],
      [
        detail({
          id: 'a',
          entity: {
            ...detail({}).entity,
            key: { kind: 'component', id: 'a' },
            loc: { file: '.ael/a.k', line: 1 },
          },
        }),
        detail({
          id: 'b',
          entity: {
            ...detail({}).entity,
            key: { kind: 'component', id: 'b' },
            loc: { file: '.ael/b.k', line: 1 },
          },
        }),
      ],
      new Map([
        ['component.a', 'added'],
        ['component.b', 'amended'],
      ]),
    );
    expect(statuses).toEqual([
      { path: '.ael/a.k', status: 'added' },
      { path: '.ael/b.k', status: 'modified' },
    ]);
  });
});

describe('findingsByFile and ancestorsOf', () => {
  it('counts located findings per file', () => {
    const out = findingsByFile([
      { loc: { file: 'a.rs', line: 1 } },
      { loc: { file: 'a.rs', line: 4 } },
      { loc: null },
    ]);
    expect([...out]).toEqual([['a.rs', 2]]);
  });

  it('lists the folders above a path, outermost first', () => {
    expect(ancestorsOf('crates/ael-ui/src/lib.rs')).toEqual([
      'crates',
      'crates/ael-ui',
      'crates/ael-ui/src',
    ]);
    expect(ancestorsOf('README.md')).toEqual([]);
  });
});
