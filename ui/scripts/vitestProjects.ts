// Single source of truth for Vitest project partitioning and Stryker unit selection.
// Pure unit tests are the default; tests requiring live `ael serve` captures must opt in via
// `*.live.test.{ts,tsx}`, WASI compiler tests via `*.wasi.test.{ts,tsx}` (or `wasm.test.ts`), and
// component tests, which render in Chromium, via `*.browser.test.tsx`.

const ALL_TESTS = ['src/**/*.test.{ts,tsx}'] as const;

export const LIVE_TESTS = ['src/**/*.live.test.{ts,tsx}'] as const;
export const BROWSER_TESTS = ['src/**/*.browser.test.tsx'] as const;
export const WASI_TESTS = ['src/ael/wasm.test.ts', 'src/**/*.wasi.test.{ts,tsx}'] as const;

export const UNIT_TEST_CONFIG = {
  include: [...ALL_TESTS],
  exclude: [...LIVE_TESTS, ...WASI_TESTS, ...BROWSER_TESTS],
};
