/** Characters that make an `impl.Glob` pattern name many files, so it is no row of its own. */
const GLOB_PATTERN = /[*?[\]{}]/;

/** Whether `path` contains glob metacharacters (`*`, `?`, `[`, `]`, `{`, `}`). */
export function isGlobPattern(path: string): boolean {
  return GLOB_PATTERN.test(path);
}

/** Static prefix before the first glob metacharacter, without a trailing slash. */
export function globPrefix(pattern: string): string {
  const at = pattern.search(GLOB_PATTERN);
  return (at === -1 ? pattern : pattern.slice(0, at)).replace(/\/$/, '');
}
