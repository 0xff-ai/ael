// Pure-JS in-memory WASI runner for `ael-wasm.wasm`.
// Shared between the browser Web Worker (`wasm.worker.ts`) and Node/Vitest tests.
import type { Inode } from '@bjorn3/browser_wasi_shim';
import {
  ConsoleStdout,
  Directory,
  File,
  OpenFile,
  PreopenDirectory,
  WASI,
} from '@bjorn3/browser_wasi_shim';

export interface CompileMeta {
  branch?: string;
  sha?: string;
}

function buildDirectoryTree(files: Record<string, Uint8Array>): Map<string, Inode> {
  const root = new Map<string, Inode>();
  for (const [rawPath, bytes] of Object.entries(files)) {
    const parts = rawPath
      .replace(/^\/+/, '')
      .split('/')
      .filter((part) => part.length > 0);
    if (parts.length === 0) {
      continue;
    }

    let current = root;
    for (let i = 0; i < parts.length - 1; i++) {
      const segment = parts[i];
      if (segment === undefined) {
        continue;
      }
      const existing = current.get(segment);
      let dir: Directory;
      if (existing instanceof Directory) {
        dir = existing;
      } else {
        dir = new Directory(new Map());
        current.set(segment, dir);
      }
      current = dir.contents;
    }
    const leaf = parts[parts.length - 1];
    if (leaf !== undefined) {
      current.set(leaf, new File(bytes));
    }
  }
  return root;
}

function concatChunks(chunks: readonly Uint8Array[]): Uint8Array {
  let total = 0;
  for (const chunk of chunks) {
    total += chunk.byteLength;
  }
  const out = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return out;
}

/**
 * Instantiate and run a compiled `ael-wasm.wasm` module against an in-memory `.ael/` file map.
 * Returns the parsed Workbench bundle JSON object.
 */
export async function runWasmCompiler(
  module: WebAssembly.Module,
  files: Record<string, Uint8Array>,
  meta: CompileMeta = {},
): Promise<unknown> {
  const stdoutChunks: Uint8Array[] = [];
  const stderrChunks: Uint8Array[] = [];

  const stdin = new OpenFile(new File(new Uint8Array(0)));
  const stdout = new ConsoleStdout((bytes) => {
    stdoutChunks.push(bytes.slice());
  });
  const stderr = new ConsoleStdout((bytes) => {
    stderrChunks.push(bytes.slice());
  });
  const workspaceDir = new PreopenDirectory('/workspace', buildDirectoryTree(files));

  const args = ['ael-wasm', '/workspace'];
  if (meta.branch) {
    args.push('--branch', meta.branch);
  }
  if (meta.sha) {
    args.push('--sha', meta.sha);
  }

  const wasi = new WASI(args, [], [stdin, stdout, stderr, workspaceDir], { debug: false });
  const instance = await WebAssembly.instantiate(module, {
    wasi_snapshot_preview1: wasi.wasiImport,
  });

  const exports = instance.exports as {
    memory: WebAssembly.Memory;
    _start: () => unknown;
  };
  const exitCode = wasi.start({ exports });
  const decoder = new TextDecoder('utf-8');

  if (exitCode !== 0) {
    const errText = decoder.decode(concatChunks(stderrChunks)).trim();
    throw new Error(errText || `ael-wasm exited with status ${exitCode}`);
  }

  const outText = decoder.decode(concatChunks(stdoutChunks));
  return JSON.parse(outText) as unknown;
}
