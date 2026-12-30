import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { assert, describe, expect, it } from 'vitest';
import { wasmBundleChunks } from './chunks';
import {
  formatGithubWorkspace,
  isGithubWorkspace,
  parseGithubWorkspace,
  workspaceLabel,
} from './github';
import { keyOf } from './keys';
import type { QueryKind, WorkbenchQuery } from './transport';
import { resolveFromChunks } from './transport';
import { runWasmCompiler } from './wasiRunner';
import { WasmBundle } from './wasm';

const repoRoot = resolve(import.meta.dirname, '../../..');
const wasmPath = join(repoRoot, 'target/wasm32-wasip1/wasm-release/ael-wasm.wasm');

function readSpecTree(root: string): Record<string, Uint8Array> {
  const out: Record<string, Uint8Array> = {};
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith('.')) {
        continue;
      }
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
      const chunks = wasmBundleChunks(WasmBundle.parse(raw));
      const read = <K extends QueryKind>(query: WorkbenchQuery<K>) =>
        resolveFromChunks(chunks, query);

      const graph = await read({ kind: 'graph' });
      const keys = Object.keys((await chunks.readIndex()).entities);
      expect(graph.matches.map((d) => keyOf(d.entity.key)).sort()).toEqual(keys.sort());
      for (const kind of ['map', 'check', 'scan', 'revisions'] as const) {
        await read({ kind });
      }
      expect(await read({ kind: 'git' })).toEqual({ branch: 'main', head: sha, dirty: false });

      const [key] = keys;
      assert.isDefined(key);
      const rendered = await read({ kind: 'renderedContext', key, scope: 'full', snippets: true });
      expect(rendered.markdown).not.toBe('');
      expect(await read({ kind: 'carried', key, scope: 'full' })).toContain(key);
      expect((await read({ kind: 'history', key })).entity).toBeDefined();
      const anchors = await read({ kind: 'anchors', keys: [key] });
      expect(anchors).toEqual({ resolved: [], unresolved: [] });

      const specFile = '.ael/system.k';
      const slice = await read({ kind: 'sourceSlice', file: specFile, start: 1, end: 20 });
      expect(slice.lines.length).toBeGreaterThan(0);
      const contract = await read({ kind: 'contract', file: specFile });
      expect(contract.items.map((item) => item.file)).toContain(specFile);
      expect(await read({ kind: 'snapshotFiles' })).toContain(specFile);
    },
  );
});
