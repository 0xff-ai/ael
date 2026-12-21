import { describe, expect, it } from 'vitest';
import type { RepoScan, ShowEntityDetail } from '../ael/schema';
import { ancestorsOf, filePath, fileStatuses, findingsByFile, workspaceFiles } from './filePaths';

const detail = (id: string, over: Partial<ShowEntityDetail> = {}): ShowEntityDetail => ({
  entity: {
    key: { kind: 'component', id },
    title: 'Pager',
    statement: 's',
    loc: { file: '.ael/pager/pager.k', line: 3 },
  } as ShowEntityDetail['entity'],
  ...over,
});

const page = <T>(items: T[]) => ({ items, limit: 15, offset: 0, total: items.length });
const noPage = page([]);

/** An otherwise empty repository scan: no hotspots, symbols or tests read. */
const emptyScan = (over: Partial<RepoScan> = {}): RepoScan => ({
  ...{
    build_units: noPage,
    cochanges: noPage,
    external_imports: noPage,
    file_count: 0,
    git: { commits_scanned: 0, disabled: false, git_available: true, shallow: false },
    group_by: 'dir' as const,
    groups: noPage,
    has_c_files: false,
    hotspots: noPage,
    languages: [],
    manifests: {},
    one_way_edges: noPage,
    public_fn_count: 0,
    public_type_count: 0,
    symbols: noPage,
    tests: noPage,
    total_lines: 0,
  },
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
  it('gathers declarations, bound code and verifiers once, sorted, without globs or packages', () => {
    const files = workspaceFiles(
      [
        detail('pager', {
          impl_binding: {
            code: [
              { kind: 'symbol', name: 'Pager', file: 'src/pager.c' },
              { kind: 'label', tag: 'x' },
              { kind: 'glob', pattern: 'src/pager*.h' },
              { kind: 'package', name: '@scope/pager' },
              { kind: 'file', path: 'src/bitvec.c' },
            ],
            verifiers: [{ kind: 'file', path: 'test/pager1.test' }],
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
      ...emptyScan(),
      hotspots: page([{ commits: 1, file: 'src/main.c', loc: 10, score: 10 }]),
      symbols: page([
        {
          file: 'src/util.c',
          importer_count: 0,
          internal: false,
          kind: 'function' as const,
          line: 1,
          precision: 'file-level' as const,
          symbol: 'util',
        },
      ]),
      tests: page([
        {
          imports_prod: [],
          is_macro_or_unindexed: false,
          sample_symbols: [],
          test_entries: 1,
          test_file: 'test/util.test',
          test_symbols: 1,
        },
      ]),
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
    const spec = (id: string): ShowEntityDetail => ({
      ...detail(id),
      entity: { ...detail(id).entity, loc: { file: `.ael/${id}.k`, line: 1 } },
    });
    expect(
      fileStatuses(
        ['.ael/a.k', '.ael/b.k'],
        [],
        [spec('a'), spec('b')],
        new Map([
          ['component.a', 'added'],
          ['component.b', 'amended'],
        ]),
      ),
    ).toEqual([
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
