/**
 * Fixture file name of an entity key: `::` (component-owned ids) becomes `.`, because `:` is not
 * a portable file-name character. Unambiguous: kinds and component slugs contain no `.`.
 */
export function fixtureName(key: string): string {
  return key.replace('::', '.');
}
