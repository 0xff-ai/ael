import { describe, expect, it } from 'vitest';
import { globPrefix, isGlobPattern } from '../ael/paths';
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

const page = <T>(items: T[]) => ({ items, total: items.length });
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
    ['app/[id]/page.tsx', 'app/[id]/page.tsx'],
    ['src/', null],
    ['/etc/passwd', null],
    ['src/../x.c', null],
    ['crates::ael-ast::src::git::tests::links', null],
    ['', null],
  ])('%j is %j', (raw, path) => {
    expect(filePath(raw)).toBe(path);
  });
});

describe('isGlobPattern and globPrefix', () => {
  it('detects glob metacharacters and extracts the static prefix', () => {
    expect(isGlobPattern('app/layout.tsx')).toBe(false);
    expect(isGlobPattern('app/[id]/page.tsx')).toBe(true);
    expect(isGlobPattern('src/**/*.ts')).toBe(true);
    expect(globPrefix('src/pager/*.c')).toBe('src/pager');
    expect(globPrefix('app/[ab]/*.tsx')).toBe('app');
    expect(globPrefix('app/layout.tsx')).toBe('app/layout.tsx');
  });
});

describe('workspaceFiles', () => {
  it('keeps exact paths with brackets or braces, and drops patterns that use them', () => {
    const files = workspaceFiles(
      [
        detail('routes', {
          impl_binding: {
            code: [
              { kind: 'file', path: 'app/[id]/page.tsx' },
              { kind: 'glob', pattern: 'app/[ab]/*.tsx' },
              { kind: 'glob', pattern: 'app/{a,b}.tsx' },
              { kind: 'glob', pattern: 'app/layout.tsx' },
            ],
          },
        }),
      ],
      {
        ...emptyScan(),
        hotspots: page([{ commits: 1, file: 'app/[...slug]/page.tsx', loc: 10, score: 10 }]),
      },
      ['templates/{{name}}.ts'],
    );
    expect(files).toEqual([
      '.ael/pager/pager.k',
      'app/[...slug]/page.tsx',
      'app/[id]/page.tsx',
      'app/layout.tsx',
      'templates/{{name}}.ts',
    ]);
  });
  it('gathers declarations, bound code and verifiers once, sorted, without globs or packages', () => {
    const files = workspaceFiles(
      [
        detail('pager', {
          impl_binding: {
            code: [
              { kind: 'symbol', name: 'Pager' },
              { kind: 'glob', pattern: 'src/pager*.h' },
              { kind: 'package', name: '@scope/pager' },
              { kind: 'file', path: 'src/bitvec.c' },
            ],
            verifiers: [{ kind: 'file', path: 'test/pager1.test' }],
          },
        }),
      ],
      undefined,
      ['./README.md', 'src/pager.c'],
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
          sample_symbols: [],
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
