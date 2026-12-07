import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  formatGithubWorkspace,
  isGithubWorkspace,
  parseGithubWorkspace,
  workspaceLabel,
} from './github';
import {
  CheckReport,
  EditContractBatch,
  GitRevisions,
  GitState,
  GraphReport,
  HistoryReport,
  MapReport,
  RenderedContext,
  RepoScan,
  SourceSlice,
} from './schema';
import { runWasmCompiler } from './wasiRunner';
import { resolveBundleEndpoint, WasmBundle } from './wasm';

const repoRoot = resolve(import.meta.dirname, '../../..');
const wasmPath = join(repoRoot, 'target/wasm32-wasip1/wasm-release/ael-wasm.wasm');

function readSpecTree(root: string): Record<string, Uint8Array> {
  const out: Record<string, Uint8Array> = {};
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith('.')) continue;
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.isFile() && (entry.name.endsWith('.k') || entry.name === 'kcl.mod')) {
        out[relative(root, full).replaceAll('\\', '/')] = new Uint8Array(readFileSync(full));
      }
    }
  };
  walk(join(root, '.ael'));
  return out;
}

describe('GitHub workspace IDs', () => {
  const sha = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';

  it('round-trips owner, repo (with dots and underscores), and SHA', () => {
    const cases = [
      { owner: 'tokio-rs', repo: 'tokio', sha },
      { owner: '0xff-ai', repo: 'ael.sh_demo', sha },
      { owner: 'preactjs', repo: 'preact', sha },
    ];
    for (const commit of cases) {
      const id = formatGithubWorkspace(commit);
      expect(isGithubWorkspace(id)).toBe(true);
      expect(parseGithubWorkspace(id)).toEqual(commit);
      expect(workspaceLabel(id)).toBe(`${commit.owner}/${commit.repo}`);
    }
  });

  it('rejects non-GitHub and malformed workspace IDs', () => {
    for (const bad of [
      'self',
      'sqlite',
      'gh-short-owner_repo',
      `gh-${sha}-_bad`,
      `gh-${sha}-owner_..`,
      `gh-${sha}-Owner_Repo`,
    ]) {
      expect(isGithubWorkspace(bad)).toBe(false);
      expect(parseGithubWorkspace(bad)).toBeUndefined();
    }
    expect(workspaceLabel('sqlite')).toBe('sqlite');
  });
});

describe('browser WASI compiler', () => {
  it.runIf(existsSync(wasmPath))(
    'compiles the repository self-spec in memory and satisfies every strict Workbench schema',
    async () => {
      const bytes = readFileSync(wasmPath);
      const module = await WebAssembly.compile(bytes);
      const files = readSpecTree(repoRoot);
      const sha = '0'.repeat(40);

      const raw = await runWasmCompiler(module, files, { branch: 'main', sha });
      const bundle = WasmBundle.parse(raw);

      const graph = GraphReport.parse(
        resolveBundleEndpoint(bundle, 'graph', undefined, new URLSearchParams()),
      );
      expect(graph.matches.length).toBeGreaterThanOrEqual(40);

      MapReport.parse(resolveBundleEndpoint(bundle, 'map', undefined, new URLSearchParams()));
      CheckReport.parse(resolveBundleEndpoint(bundle, 'check', undefined, new URLSearchParams()));
      RepoScan.parse(resolveBundleEndpoint(bundle, 'scan', undefined, new URLSearchParams()));
      GitRevisions.parse(
        resolveBundleEndpoint(bundle, 'revisions', undefined, new URLSearchParams()),
      );
      const git = GitState.parse(
        resolveBundleEndpoint(bundle, 'git', undefined, new URLSearchParams()),
      );
      expect(git).toEqual({ branch: 'main', head: sha, dirty: false });

      const firstKey = Object.keys(bundle.index.entities)[0];
      expect(firstKey).toBeDefined();
      if (firstKey !== undefined) {
        const encoded = encodeURIComponent(firstKey);
        RenderedContext.parse(
          resolveBundleEndpoint(
            bundle,
            'context',
            encoded,
            new URLSearchParams({ format: 'markdown' }),
          ),
        );
        HistoryReport.parse(
          resolveBundleEndpoint(bundle, 'history', encoded, new URLSearchParams()),
        );
      }

      const specFile = '.ael/system.k';
      const slice = SourceSlice.parse(
        resolveBundleEndpoint(
          bundle,
          'source',
          undefined,
          new URLSearchParams({ file: specFile, start: '1', end: '20' }),
        ),
      );
      expect(slice.lines.length).toBeGreaterThan(0);
      EditContractBatch.parse(
        resolveBundleEndpoint(
          bundle,
          'contract',
          undefined,
          new URLSearchParams({ file: specFile }),
        ),
      );
    },
  );
});
