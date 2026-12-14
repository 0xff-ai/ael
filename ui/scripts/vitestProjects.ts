// Single source of truth for Vitest project partitioning and Stryker unit selection.
// Pure unit tests are the default; tests requiring live `ael serve` captures must opt in via
// `*.live.test.{ts,tsx}` (or remain in LEGACY_LIVE_TESTS until migrated, which may only shrink).

export const ALL_TESTS = ['src/**/*.test.{ts,tsx}'] as const;

export const LEGACY_LIVE_TESTS = [
  'src/ael/graph.test.ts',
  'src/ael/schema.test.ts',
  'src/app/sections.test.ts',
  'src/atlas/elk.test.ts',
  'src/atlas/focus.test.ts',
  'src/atlas/projection.test.ts',
  'src/chrome/explorerTree.test.ts',
  'src/chrome/jumpMatch.test.ts',
  'src/chrome/sidemapLayout.test.ts',
  'src/diagrams/layouts.test.ts',
  'src/document/BoundaryChart.layout.test.ts',
  'src/document/fields.test.ts',
  'src/document/references.test.ts',
  'src/reading/order.test.ts',
  'src/reading/passage.test.ts',
  'src/reading/relations.test.ts',
  'src/reading/window.test.ts',
  'src/review/EditContractView.test.ts',
  'src/review/MapView.test.ts',
  'src/review/diagnostics.test.ts',
  'src/review/history.test.ts',
  'src/review/markdown.test.ts',
  'src/review/provenance.test.ts',
  'src/review/status.test.ts',
  'src/review/waivers.test.ts',
] as const;

export const LIVE_TESTS = [...LEGACY_LIVE_TESTS, 'src/**/*.live.test.{ts,tsx}'] as const;
export const WASI_TESTS = ['src/ael/wasm.test.ts', 'src/**/*.wasi.test.{ts,tsx}'] as const;

export const UNIT_TEST_CONFIG = {
  include: [...ALL_TESTS],
  exclude: [...LIVE_TESTS, ...WASI_TESTS],
};
