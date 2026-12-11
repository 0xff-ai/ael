import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

const uiRoot = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

// Pure unit and property tests only (no globalSetup, no files importing src/testing/live.ts).
// Lives under src/testing/ so `.ael/kcl.mod` ignores it alongside globalSetup.ts and live.ts.
export default defineConfig({
  root: uiRoot,
  test: {
    include: [
      'src/ael/keys.test.ts',
      'src/ael/search.test.ts',
      'src/ael/properties.test.ts',
      'src/ael/source.test.ts',
      'src/ael/title.test.ts',
      'src/app/frame.test.ts',
      'src/app/queryClient.test.ts',
      'src/atlas/view.test.ts',
      'src/atoms/codeSpans.test.ts',
      'src/atoms/nearestItem.test.ts',
      'src/atoms/pathSegments.test.ts',
      'src/chrome/filePaths.test.ts',
      'src/diagrams/properties.test.ts',
      'src/document/SourceSnippet.test.ts',
      'src/document/aelHighlight.test.ts',
      'src/document/sourceModel.test.ts',
    ],
    environment: 'node',
    testTimeout: 30_000,
  },
});
