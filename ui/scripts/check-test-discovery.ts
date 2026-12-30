import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join, matchesGlob, sep } from 'node:path';
import { BROWSER_TESTS, LIVE_TESTS, UNIT_TEST_CONFIG, WASI_TESTS } from './vitestProjects.ts';

const tests = readdirSync('src', { recursive: true, encoding: 'utf8' })
  .filter((file) => /\.test\.tsx?$/.test(file))
  .map((file) => `src/${file.split(sep).join('/')}`);

const visited = new Set<string>();
function checkImports(file: string, chain: string[]) {
  if (file === 'src/testing/live.ts') {
    throw new Error(`Test without live captures imports them: ${[...chain, file].join(' -> ')}`);
  }
  if (visited.has(file)) {
    return;
  }
  visited.add(file);

  const source = readFileSync(file, 'utf8');
  const imports = /^\s*(?:import|export)\s+(?:[^;'"]*?\bfrom\s*)?['"](\.[^'"]+)['"]/gm;
  for (const [, specifier] of source.matchAll(imports)) {
    if (!specifier) {
      continue;
    }
    const base = join(dirname(file), specifier)
      .split(sep)
      .join('/')
      .replace(/\.jsx?$/, '');
    const dependency = [
      base,
      `${base}.ts`,
      `${base}.tsx`,
      `${base}/index.ts`,
      `${base}/index.tsx`,
    ].find((path) => /\.tsx?$/.test(path) && existsSync(path));
    if (dependency) {
      checkImports(dependency, [...chain, file]);
    }
  }
}

const counts = { unit: 0, live: 0, wasi: 0, browser: 0 };
for (const file of tests) {
  const matches = (patterns: readonly string[]) =>
    patterns.some((pattern) => matchesGlob(file, pattern));
  const projects = {
    unit: matches(UNIT_TEST_CONFIG.include) && !matches(UNIT_TEST_CONFIG.exclude),
    live: matches(LIVE_TESTS),
    wasi: matches(WASI_TESTS),
    browser: matches(BROWSER_TESTS),
  };
  const names = Object.entries(projects)
    .filter(([, included]) => included)
    .map(([name]) => name);
  if (names.length !== 1) {
    throw new Error(`${file} belongs to ${names.length} projects: ${names.join(', ')}`);
  }
  if (projects.unit) {
    counts.unit++;
    checkImports(file, []);
  }
  if (projects.live) {
    counts.live++;
  }
  if (projects.wasi) {
    counts.wasi++;
  }
  if (projects.browser) {
    counts.browser++;
    checkImports(file, []);
  }
}

console.log(
  `test discovery ok: ${counts.unit} unit, ${counts.live} live, ${counts.wasi} wasi, ${counts.browser} browser (${tests.length} total)`,
);
