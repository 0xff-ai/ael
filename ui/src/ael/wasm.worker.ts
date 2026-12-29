// Dedicated Web Worker compiling `.ael/` specifications inside `ael-wasm.wasm` off the main thread.
import type { CompileMeta } from './wasiRunner';
import { runWasmCompiler } from './wasiRunner';

export interface WasmWorkerRequest {
  id: number;
  wasmUrl: string;
  files: Record<string, Uint8Array>;
  meta: CompileMeta;
}

export type WasmWorkerResponse =
  | { id: number; ok: true; bundle: unknown }
  | { id: number; ok: false; error: string };

let cachedUrl: string | undefined;
let cachedModule: Promise<WebAssembly.Module> | undefined;

/** Download and compile the compiler, streaming when the server labels it `application/wasm`. */
async function compileModule(wasmUrl: string): Promise<WebAssembly.Module> {
  const response = await fetch(wasmUrl);
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    throw new Error(
      `Failed to fetch AEL WASM compiler (${response.status} ${response.statusText})`,
    );
  }
  if (typeof WebAssembly.compileStreaming === 'function') {
    const streamed = response.clone();
    try {
      const module = await WebAssembly.compileStreaming(streamed);
      // The clone shares one download: release the untouched original instead of buffering it.
      await response.body?.cancel().catch(() => undefined);
      return module;
    } catch {
      // Fallback when a dev/preview server serves `.wasm` without `application/wasm`.
      await streamed.body?.cancel().catch(() => undefined);
    }
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

/** The compiler for `wasmUrl`, compiled once. A failed load is forgotten so a retry starts over. */
function loadModule(wasmUrl: string): Promise<WebAssembly.Module> {
  if (cachedModule !== undefined && cachedUrl === wasmUrl) {
    return cachedModule;
  }
  const pending = compileModule(wasmUrl);
  cachedUrl = wasmUrl;
  cachedModule = pending;
  // Only this load may clear itself: a newer load for another URL may have replaced it.
  pending.catch(() => {
    if (cachedModule === pending) {
      cachedModule = undefined;
      cachedUrl = undefined;
    }
  });
  return pending;
}

self.addEventListener('message', (event: MessageEvent<WasmWorkerRequest>) => {
  const { id, wasmUrl, files, meta } = event.data;
  void (async () => {
    try {
      const module = await loadModule(wasmUrl);
      const bundle = await runWasmCompiler(module, files, meta);
      const response: WasmWorkerResponse = { id, ok: true, bundle };
      self.postMessage(response);
    } catch (error: unknown) {
      const response: WasmWorkerResponse = {
        id,
        ok: false,
        error: error instanceof Error ? error.message : String(error),
      };
      self.postMessage(response);
    }
  })();
});
