// Dedicated Web Worker compiling `.ael/` specifications inside `ael-wasm.wasm` off the main thread.
import { type CompileMeta, runWasmCompiler } from './wasiRunner';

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

async function loadModule(wasmUrl: string): Promise<WebAssembly.Module> {
  if (cachedModule !== undefined && cachedUrl === wasmUrl) {
    return cachedModule;
  }
  cachedUrl = wasmUrl;
  cachedModule = (async () => {
    const response = await fetch(wasmUrl);
    if (!response.ok) {
      throw new Error(
        `Failed to fetch AEL WASM compiler (${response.status} ${response.statusText})`,
      );
    }
    if (typeof WebAssembly.compileStreaming === 'function') {
      try {
        return await WebAssembly.compileStreaming(response.clone());
      } catch {
        // Fallback when a dev/preview server serves `.wasm` without `application/wasm`.
      }
    }
    return WebAssembly.compile(await response.arrayBuffer());
  })().catch((error: unknown) => {
    cachedModule = undefined;
    cachedUrl = undefined;
    throw error;
  });
  return cachedModule;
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
