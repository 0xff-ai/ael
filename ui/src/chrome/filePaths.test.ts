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
    const emptyPage = { items: [], limit: 15, offset: 0, total: 0 };
    const files = workspaceFiles([], {
      build_units: emptyPage,
      cochanges: emptyPage,
      external_imports: emptyPage,
      file_count: 2,
      git: { commits_scanned: 1, disabled: false, git_available: true, shallow: false },
      group_by: 'dir',
      groups: emptyPage,
      has_c_files: false,
      hotspots: {
        items: [{ commits: 1, file: 'src/main.c', loc: 10, score: 10 }],
        limit: 15,
        offset: 0,
        total: 1,
      },
      languages: ['C'],
      manifests: {},
      one_way_edges: emptyPage,
      public_fn_count: 0,
      public_type_count: 0,
      symbols: {
        items: [
          {
            file: 'src/util.c',
            importer_count: 0,
            internal: false,
            kind: 'function',
            line: 1,
            precision: 'file-level',
            symbol: 'util',
          },
        ],
        limit: 15,
        offset: 0,
        total: 1,
      },
      tests: {
        items: [
          {
            imports_prod: [],
            sample_symbols: [],
            test_file: 'test/util.test',
            test_symbols: 1,
          },
        ],
        limit: 15,
        offset: 0,
        total: 1,
      },
      total_lines: 20,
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
